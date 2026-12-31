//! The appointments of the user, with the sign-in of their browser.
//!
//! Doctolib does not let programs sign in with a password. Its identity
//! service keeps a browser signed in with a cookie, and `doctolib` uses a copy
//! of it: with this cookie, the service starts a new session on request, which
//! lasts a few minutes, and usually replaces the cookie. Only the cookie is
//! stored, in the keychain. It goes to Doctolib only and is never logged.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use jiff::Timestamp;
use reqwest::cookie::Jar;
use secrecy::{ExposeSecret as _, SecretString};
use serde::Deserialize;
use tokio::sync::{Mutex, MutexGuard};

use crate::client::USER_AGENT;
use crate::http::Http;
use crate::keywords::full_name;
use crate::model::{Address, Appointments, OwnAppointment, People, SignedIn};
use crate::{Client, Config, Country, Error, Keychain};

/// The variable with the cookie, instead of the keychain.
pub const ENV_SESSION: &str = "DOCTOLIB_SESSION";

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";
/// Where the browser sends it.
const REALM: &str = "/authn/patient/realms/doctolib-patient/";
/// The cookie of a new session.
const TOKEN: &str = "_doctolib_idp_access_token";
const PATH: &str = "/account/appointments.json";

/// A session lasts 10 minutes.
const SESSION: Duration = Duration::from_mins(8);
/// The most redirects of a sign-in.
const STEPS: usize = 6;

/// Where the sign-in comes from.
#[derive(Debug, Clone)]
pub enum Login {
    /// The keychain, which also gets the replaced cookies.
    Keychain(Keychain),
    /// The value of the cookie, like from [`ENV_SESSION`].
    Given(SecretString),
    /// There is none.
    None,
}

impl Login {
    /// The cookie of [`ENV_SESSION`], else the keychain if there is one.
    pub fn from_env(env: &impl Fn(&str) -> Option<String>) -> Self {
        if let Some(text) = env(ENV_SESSION).filter(|text| !text.is_empty()) {
            return cookie(&text).map_or(Self::None, Self::Given);
        }
        Keychain::open(env).map_or(Self::None, Self::Keychain)
    }
}

/// The value of the cookie in what a browser copies: the value alone, a line
/// of a table, a header or a whole request.
fn cookie(text: &str) -> Option<SecretString> {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let named = text.match_indices(IDENTITY).filter_map(|(start, name)| {
        let rest = &text[start + name.len()..];
        // Not a longer name.
        let value = rest.trim_start_matches(|c| !part(c));
        (value.len() < rest.len()).then_some(value)
    });
    let alone = text.trim_matches(|c| !part(c));
    let tokens = named.chain([alone]).filter_map(|value| {
        let token = value.split(|c| !part(c)).next()?;
        (token.starts_with("eyJ") && token.split('.').count() == 3).then_some((value, token))
    });
    // What stands alone has nothing after it.
    let mut tokens = tokens.filter(|(value, token)| *value != alone || value == token);
    tokens.next().map(|(_, token)| token.into())
}

/// When a token ends, if it says so.
fn end(token: &SecretString) -> Option<Timestamp> {
    #[derive(Deserialize)]
    struct Claims {
        exp: i64,
    }
    let claims = token.expose_secret().split('.').nth(1)?;
    let claims = BASE64_URL_SAFE_NO_PAD.decode(claims).ok()?;
    let claims: Claims = serde_json::from_slice(&claims).ok()?;
    Timestamp::from_second(claims.exp)
        .ok()
        .filter(|end| *end > Timestamp::UNIX_EPOCH)
}

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    confirmed: Vec<Item>,
    #[serde(default)]
    pending: Vec<Item>,
    #[serde(default)]
    done: Vec<Item>,
    has_next_page: Option<bool>,
    /// Where the next page starts. Without it, pages have numbers.
    next_cursor: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    id: serde_json::Value,
    start_date: String,
    end_date: Option<String>,
    canceled: Option<bool>,
    substitute_name: Option<String>,
    profile: Option<Profile>,
    visit_motive: Option<Motive>,
    patient: Option<Patient>,
    practice: Option<Practice>,
}

#[derive(Deserialize)]
struct Practice {
    address: Option<String>,
    zipcode: Option<String>,
    city: Option<String>,
}

#[derive(Deserialize)]
struct Profile {
    name_with_title: Option<String>,
    speciality: Option<String>,
    link: Option<String>,
}

#[derive(Deserialize)]
struct Motive {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Patient {
    first_name: Option<String>,
    last_name: Option<String>,
}

impl Item {
    fn appointment(self, http: &Http) -> OwnAppointment {
        let profile = self.profile.unwrap_or(Profile {
            name_with_title: None,
            speciality: None,
            link: None,
        });
        let patient = self
            .patient
            .map(|p| full_name(&[p.first_name, p.last_name]));
        let id = match self.id {
            serde_json::Value::String(id) => Some(id),
            serde_json::Value::Number(id) => Some(id.to_string()),
            _ => None,
        };
        OwnAppointment {
            id,
            start: self.start_date,
            end: self.end_date,
            practitioner: full_name(&[profile.name_with_title]),
            speciality: profile.speciality,
            substitute: self.substitute_name,
            visit_reason: self.visit_motive.and_then(|motive| motive.name),
            patient: patient.filter(|name| !name.is_empty()),
            address: self.practice.map(|practice| Address {
                street: practice.address,
                zipcode: practice.zipcode,
                city: practice.city,
            }),
            canceled: self.canceled.unwrap_or(false),
            pending: false,
            url: profile
                .link
                .and_then(|link| http.page(&link))
                .map(Into::into),
        }
    }
}

/// The account of the user.
pub struct Account {
    pub(crate) http: Http,
    jar: Arc<Jar>,
    login: Login,
    pub(crate) session: Mutex<Session>,
    /// How long to wait before looking for a change again.
    pub(crate) pause: Duration,
}

#[derive(Default)]
pub(crate) struct Session {
    start: Option<Instant>,
    /// What requests that change something need.
    pub(crate) token: Option<String>,
    /// The number of the reservation that Doctolib holds in this session.
    pub(crate) held: Option<u64>,
    /// The cookie that replaced the given one, which cannot be stored.
    newest: Option<SecretString>,
}

impl Session {
    pub(crate) fn fresh(&self) -> bool {
        self.start.is_some_and(|start| start.elapsed() < SESSION)
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The client would show its cookies.
        f.debug_struct("Account").finish_non_exhaustive()
    }
}

impl Account {
    /// The account of `login`. It shares the limits of `client`.
    pub fn new(client: &Client, config: &Config, login: Login) -> Result<Self, Error> {
        let jar = Arc::new(Jar::default());
        let http = client
            .doctolib
            .with_cookies(config, USER_AGENT, Arc::clone(&jar))?;
        Ok(Self {
            http,
            jar,
            login,
            session: Mutex::default(),
            pause: config.limits.interval * 2,
        })
    }

    /// Signs in with the cookie in `text`, as copied from a browser, and
    /// stores it if Doctolib accepts it.
    pub async fn login(
        client: &Client,
        config: &Config,
        keychain: &Keychain,
        text: &str,
    ) -> Result<SignedIn, Error> {
        let Some(given) = cookie(text) else {
            let message = format!("there is no cookie {IDENTITY} in the input");
            return Err(Error::InvalidInput(message));
        };
        let account = Self::new(client, config, Login::Given(given.clone()))?;
        let mut newest = None;
        account.renew(&mut newest).await?;
        let newest = newest.unwrap_or(given);
        keychain.set(&newest)?;
        Ok(SignedIn { signed_in: true })
    }

    /// Starts a new session, with `newest` instead of a given cookie. Puts
    /// the cookie that replaces the used one there, also if a later step fails.
    async fn renew(&self, newest: &mut Option<SecretString>) -> Result<(), Error> {
        let identity = match &self.login {
            Login::Keychain(keychain) => keychain.get()?,
            Login::Given(cookie) => Some(newest.as_ref().unwrap_or(cookie).clone()),
            Login::None => None,
        };
        let identity = identity.ok_or(Error::LoginRequired)?;
        if end(&identity).is_some_and(|end| end <= Timestamp::now()) {
            return Err(Error::LoginRequired);
        }
        let set = format!("{IDENTITY}={}; Path={REALM}", identity.expose_secret());
        self.jar.add_cookie_str(&set, &self.http.url("/"));

        let mut url = self.http.url("/auth/patient_de");
        url.set_query(Some("origin=%2Faccount%2Fappointments"));
        for _ in 0..STEPS {
            let step = self.http.step(url.clone()).await?;
            let mut signed_in = false;
            for (name, value) in step.cookies {
                if name == IDENTITY && !value.is_empty() {
                    *newest = Some(value.into());
                } else if name == TOKEN && !value.is_empty() {
                    signed_in = true;
                }
            }
            if signed_in {
                return Ok(());
            }
            // Without a redirect, it is the page to sign in.
            let next = step.next.ok_or(Error::LoginRequired)?;
            url = self.http.page(next.as_str()).ok_or_else(elsewhere)?;
        }
        Err(Error::LoginRequired)
    }

    /// Starts a new session and keeps the replaced cookie.
    pub(crate) async fn start(&self, session: &mut Session) -> Result<(), Error> {
        let mut newest = session.newest.clone();
        let renewed = self.renew(&mut newest).await;
        match (&self.login, newest) {
            (Login::Keychain(keychain), Some(newest)) => keychain.set(&newest)?,
            (_, newest) => session.newest = newest,
        }
        renewed?;
        session.start = Some(Instant::now());
        session.token = None;
        Ok(())
    }

    /// A session that Doctolib accepts, for several requests.
    pub(crate) async fn ready(&self) -> Result<MutexGuard<'_, Session>, Error> {
        let mut session = self.session.lock().await;
        if !session.fresh() {
            self.start(&mut session).await?;
        }
        Ok(session)
    }

    /// The appointments of the account: those to come, or with `past` every one
    /// of the past instead.
    pub async fn appointments(&self, past: bool) -> Result<Appointments, Error> {
        let old = self.session.lock().await.fresh();
        let mut session = self.ready().await?;
        let load = async || {
            if past {
                self.past().await
            } else {
                self.list().await
            }
        };
        match load().await {
            // Doctolib can end a session earlier.
            Err(Error::LoginRequired) if old => {
                self.start(&mut session).await?;
                load().await
            }
            list => list,
        }
    }

    /// The people in the account.
    pub async fn people(&self) -> Result<People, Error> {
        let old = self.session.lock().await.fresh();
        let mut session = self.ready().await?;
        let people = match self.persons().await {
            // Doctolib can end a session earlier.
            Err(Error::LoginRequired) if old => {
                self.start(&mut session).await?;
                self.persons().await?
            }
            people => people?,
        };
        let zone = Country::Germany.time_zone();
        let today = zone.to_datetime(Timestamp::now()).date();
        let people = people.iter().map(|person| person.shown(today));
        Ok(People {
            people: people.collect(),
        })
    }

    /// Every appointment of the past, in a session that is there.
    async fn past(&self) -> Result<Appointments, Error> {
        let mut past = Vec::new();
        let (mut page, mut cursor) = (1, None);
        loop {
            let mut query = vec![("past", "true".to_owned()), ("page", page.to_string())];
            query.extend(cursor.map(|cursor| ("cursor", cursor)));
            let data = self.http.get::<Answer>(PATH, &query).await?.data;
            // An empty page is the end, whatever else it says.
            let more = data.has_next_page == Some(true) && !data.done.is_empty();
            past.extend(self.own(data.done));
            if !more {
                break;
            }
            cursor = match data.next_cursor {
                Some(serde_json::Value::String(cursor)) => Some(cursor),
                Some(serde_json::Value::Number(cursor)) => Some(cursor.to_string()),
                _ => None,
            };
            page += u32::from(cursor.is_none());
        }
        Ok(Appointments {
            confirmed: Vec::new(),
            pending: Vec::new(),
            past,
            more: false,
        })
    }

    /// The appointments to come, in a session that is there.
    pub(crate) async fn list(&self) -> Result<Appointments, Error> {
        let data = self.http.get::<Answer>(PATH, &[]).await?.data;
        let mut pending = self.own(data.pending);
        for own in &mut pending {
            own.pending = true;
        }
        Ok(Appointments {
            confirmed: self.own(data.confirmed),
            pending,
            past: Vec::new(),
            more: data.has_next_page.unwrap_or(false),
        })
    }

    fn own(&self, items: Vec<Item>) -> Vec<OwnAppointment> {
        let items = items.into_iter();
        items.map(|item| item.appointment(&self.http)).collect()
    }
}

fn elsewhere() -> Error {
    Error::UnexpectedAnswer {
        path: "/auth/patient_de".to_owned(),
        reason: "the sign-in leads to another site".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &str = "eyJhbGci.eyJleHAiOjE3OTg3NTYyMDB9.sig-na_ture";

    #[test]
    fn finds_the_cookie_in_what_browsers_copy() {
        let found = |text: &str| cookie(text).map(|found| found.expose_secret().to_owned());
        for text in [
            VALUE.to_owned(),
            format!(" \"{VALUE}\"\n"),
            format!("KEYCLOAK_IDENTITY\t{VALUE}\twww.doctolib.de\t/authn"),
            format!("a=1; KEYCLOAK_IDENTITY_LEGACY=eyJ.x.y; KEYCLOAK_IDENTITY={VALUE}; b=2"),
            format!(
                "curl 'https://x' \\\n  -H 'Cookie: KEYCLOAK_IDENTITY={VALUE}' \\\n  -H 'A: b'"
            ),
        ] {
            assert_eq!(found(&text).as_deref(), Some(VALUE), "{text}");
        }
        for text in [
            String::new(),
            "some text".to_owned(),
            "KEYCLOAK_IDENTITY=".to_owned(),
            "KEYCLOAK_IDENTITY=short".to_owned(),
            format!("{TOKEN}={VALUE}"),
        ] {
            assert_eq!(found(&text), None, "{text}");
        }
    }

    #[test]
    fn reads_the_end_of_a_token() {
        assert_eq!(end(&VALUE.into()).unwrap().as_second(), 1_798_756_200);
        for token in ["", "a.b.c", "a.eyJhIjoxfQ.c", "a.eyJleHAiOjB9.c"] {
            assert_eq!(end(&token.into()), None, "{token}");
        }
    }

    #[test]
    fn takes_the_cookie_of_the_environment_first() {
        let login = |session: &str| {
            Login::from_env(&|name| {
                let value = if name == ENV_SESSION { session } else { "1" };
                Some(value.to_owned())
            })
        };
        assert!(matches!(login(VALUE), Login::Given(_)));
        assert!(!format!("{:?}", login(VALUE)).contains("eyJ"));
        assert!(matches!(login("nonsense"), Login::None));
        // The keychain is turned off.
        assert!(matches!(login(""), Login::None));
    }
}
