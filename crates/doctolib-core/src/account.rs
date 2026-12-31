//! The user's appointments, accessed with their browser sign-in.
//!
//! Doctolib doesn't let programs sign in with a password. Its identity service
//! keeps browsers signed in with a cookie, and `doctolib` uses a copy of that
//! cookie. The service exchanges it for a session that lasts a few minutes and
//! usually rotates the cookie in the process. Only this cookie is stored, in
//! the keychain. It is sent to Doctolib only and never logged.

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
use crate::lookup::full_name;
use crate::model::{Address, Appointments, OwnAppointment, People, SignedIn};
use crate::{Client, Config, Country, Error, Keychain, tr};

/// Environment variable that supplies the cookie instead of the keychain.
pub const ENV_SESSION: &str = "DOCTOLIB_SESSION";

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";
/// The path that browsers send it to.
const REALM: &str = "/authn/patient/realms/doctolib-patient/";
/// The session cookie.
const TOKEN: &str = "_doctolib_idp_access_token";
const PATH: &str = "/account/appointments.json";

/// Sessions last 10 minutes; renew a little earlier.
const SESSION: Duration = Duration::from_mins(8);
/// Maximum number of redirects during sign-in.
const STEPS: usize = 6;

/// Where the sign-in cookie comes from.
#[derive(Debug, Clone)]
pub enum Login {
    /// The keychain. Rotated cookies are written back to it.
    Keychain(Keychain),
    /// A fixed cookie value, e.g. from [`ENV_SESSION`].
    Given(SecretString),
    /// No sign-in available.
    None,
}

impl Login {
    /// Uses the cookie from [`ENV_SESSION`], or the keychain if it isn't set.
    /// A cookie from another country's site doesn't count. Nobody has said
    /// where this one is from, so if it doesn't say so either, it only counts
    /// for the default country.
    pub fn from_env(env: &impl Fn(&str) -> Option<String>, country: Country) -> Self {
        if let Some(text) = env(ENV_SESSION).filter(|text| !text.is_empty()) {
            let found =
                cookie(&text).filter(|cookie| issuer(cookie).unwrap_or_default() == country);
            return found.map_or(Self::None, Self::Given);
        }
        let keychain = Keychain::open(env).map(|keychain| keychain.for_country(country));
        keychain.map_or(Self::None, Self::Keychain)
    }
}

/// Extracts the cookie value from whatever the user copied from their browser:
/// the bare value, a table row, a header or an entire request.
fn cookie(text: &str) -> Option<SecretString> {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let named = text.match_indices(IDENTITY).filter_map(|(start, name)| {
        let rest = &text[start + name.len()..];
        // Skip longer names that merely start with this one.
        let value = rest.trim_start_matches(|c| !part(c));
        (value.len() < rest.len()).then_some(value)
    });
    let alone = text.trim_matches(|c| !part(c));
    let tokens = named.chain([alone]).filter_map(|value| {
        let token = value.split(|c| !part(c)).next()?;
        (token.starts_with("eyJ") && token.split('.').count() == 3).then_some((value, token))
    });
    // A bare value must not be followed by anything else.
    let mut tokens = tokens.filter(|(value, token)| *value != alone || value == token);
    tokens.next().map(|(_, token)| token.into())
}

/// What a token says about itself.
#[derive(Deserialize)]
struct Claims {
    exp: Option<i64>,
    /// URL of the site that issued it.
    iss: Option<String>,
}

fn claims(token: &SecretString) -> Option<Claims> {
    let claims = token.expose_secret().split('.').nth(1)?;
    let claims = BASE64_URL_SAFE_NO_PAD.decode(claims).ok()?;
    serde_json::from_slice(&claims).ok()
}

/// Expiry time of a token, if it has one.
fn end(token: &SecretString) -> Option<Timestamp> {
    let end = Timestamp::from_second(claims(token)?.exp?).ok();
    end.filter(|end| *end > Timestamp::UNIX_EPOCH)
}

/// The country whose site issued a token, if it says so.
fn issuer(token: &SecretString) -> Option<Country> {
    Country::of_url(&claims(token)?.iss?)
}

/// Whether a token may be from this country's site. Unknown ones may be.
fn is_from(token: &SecretString, country: Country) -> bool {
    issuer(token).is_none_or(|issuer| issuer == country)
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
    /// Cursor for the next page. If missing, pages are numbered.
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
    #[serde(rename = "speciality")]
    specialty: Option<String>,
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
            specialty: None,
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
            specialty: profile.specialty,
            substitute: self.substitute_name,
            appointment_type: self.visit_motive.and_then(|motive| motive.name),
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

/// A client for searches, see [`Account::reader`].
#[derive(Debug)]
pub enum Reader {
    /// Uses the user's session.
    SignedIn(Client),
    /// Anonymous, because the user isn't signed in.
    Anonymous(Client),
    /// Anonymous, because the user's session has expired or can't be renewed.
    Expired(Client),
}

impl Reader {
    /// The client, signed in or not.
    pub fn client(self) -> Client {
        let (Self::SignedIn(client) | Self::Anonymous(client) | Self::Expired(client)) = self;
        client
    }
}

/// The user's Doctolib account.
pub struct Account {
    pub(crate) http: Http,
    pub(crate) country: Country,
    jar: Arc<Jar>,
    login: Login,
    pub(crate) session: Mutex<Session>,
    /// Delay between checks for whether a change has gone through.
    pub(crate) pause: Duration,
}

#[derive(Default)]
pub(crate) struct Session {
    start: Option<Instant>,
    /// CSRF token required by requests that change something.
    pub(crate) token: Option<String>,
    /// ID of the reservation Doctolib is holding in this session.
    pub(crate) held: Option<u64>,
    /// Rotated replacement for a fixed cookie, which can't be written back.
    newest: Option<SecretString>,
    /// Cookie that Doctolib no longer accepts.
    expired: Option<SecretString>,
}

impl Session {
    pub(crate) fn fresh(&self) -> bool {
        self.start.is_some_and(|start| start.elapsed() < SESSION)
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Debug output of the HTTP client would include cookies.
        f.debug_struct("Account").finish_non_exhaustive()
    }
}

impl Account {
    /// Opens the account behind `login`. Shares its rate limits with `client`.
    pub fn new(client: &Client, config: &Config, login: Login) -> Result<Self, Error> {
        let jar = Arc::new(Jar::default());
        let http = client
            .doctolib
            .with_cookies(config, USER_AGENT, Arc::clone(&jar))?;
        Ok(Self {
            http,
            country: config.country,
            jar,
            login,
            session: Mutex::default(),
            pause: config.limits.interval * 2,
        })
    }

    /// Signs in with a cookie copied from a browser and stores it if Doctolib
    /// accepts it.
    pub async fn login(
        client: &Client,
        config: &Config,
        keychain: &Keychain,
        text: &str,
    ) -> Result<SignedIn, Error> {
        let Some(given) = cookie(text) else {
            let message = tr!(
                en: "the input doesn't contain a {IDENTITY} cookie",
                de: "Die Eingabe enthält kein Cookie {IDENTITY}",
                fr: "les données saisies ne contiennent pas de cookie {IDENTITY}",
                it: "i dati inseriti non contengono un cookie {IDENTITY}",
            );
            return Err(Error::InvalidInput(message));
        };
        if !is_from(&given, config.country) {
            let site = config.country.base_url();
            let message = tr!(
                en: "this cookie isn't from {site}: choose the country it belongs to with --country",
                de: "Dieses Cookie stammt nicht von {site}. Wählen Sie mit --country das Land, zu dem es gehört",
                fr: "ce cookie ne vient pas de {site} : choisissez son pays avec --country",
                it: "questo cookie non proviene da {site}: scegli il suo paese con --country",
            );
            return Err(Error::InvalidInput(message));
        }
        let account = Self::new(client, config, Login::Given(given.clone()))?;
        let _alone = keychain.exclusive().await?;
        let mut newest = None;
        account.renew(&mut newest).await?;
        let newest = newest.unwrap_or(given);
        keychain.set(&newest)?;
        // This may be a different account.
        client.forget_account().map_err(Error::State)?;
        Ok(SignedIn { signed_in: true })
    }

    /// The saved cookie, or `newest` instead of a fixed one.
    fn identity(&self, newest: Option<&SecretString>) -> Result<Option<SecretString>, Error> {
        Ok(match &self.login {
            Login::Keychain(keychain) => keychain.get()?,
            Login::Given(cookie) => Some(newest.unwrap_or(cookie).clone()),
            Login::None => None,
        })
    }

    /// Starts a new session. `newest` takes precedence over a fixed cookie and
    /// receives the rotated one, even if a later step fails.
    async fn renew(&self, newest: &mut Option<SecretString>) -> Result<(), Error> {
        let identity = self.identity(newest.as_ref())?;
        let identity = identity.ok_or(Error::LoginRequired)?;
        let expired = end(&identity).is_some_and(|end| end <= Timestamp::now());
        // Never send it to another country's site.
        if expired || !is_from(&identity, self.country) {
            return Err(Error::LoginRequired);
        }
        let set = format!("{IDENTITY}={}; Path={REALM}", identity.expose_secret());
        self.jar.add_cookie_str(&set, &self.http.url("/"));

        let path = format!("/auth/patient_{}", self.country.code());
        let mut url = self.http.url(&path);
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
            // No redirect means we've landed on the sign-in page.
            let next = step.next.ok_or(Error::LoginRequired)?;
            url = self
                .http
                .page(next.as_str())
                .ok_or_else(|| elsewhere(&path))?;
        }
        Err(Error::LoginRequired)
    }

    /// Starts a new session and saves the rotated cookie.
    pub(crate) async fn start(&self, session: &mut Session) -> Result<(), Error> {
        // Another process may be about to replace the cookie.
        let _alone = match &self.login {
            Login::Keychain(keychain) => keychain.exclusive().await?,
            _ => None,
        };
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

    /// Returns a valid session, renewing it if necessary.
    pub(crate) async fn ready(&self) -> Result<MutexGuard<'_, Session>, Error> {
        let mut session = self.session.lock().await;
        if !session.fresh() {
            self.start(&mut session).await?;
        }
        Ok(session)
    }

    /// Adds the session to a client. A fixed cookie may belong to a different
    /// account each time, so profiles loaded with it aren't cached.
    fn signed_in(&self, client: &Client) -> Result<Client, Error> {
        let mut client = client.with_session(self.country, self.http.clone())?;
        client.profiles = client
            .profiles
            .filter(|_| !matches!(self.login, Login::Given(_)));
        Ok(client)
    }

    /// Returns a client for searches that uses the user's session if they are
    /// signed in. Otherwise, or if the session can't be renewed, it is
    /// anonymous. Fails only if no requests are allowed at the moment.
    pub async fn reader(&self, client: &Client) -> Result<Reader, Error> {
        let mut session = self.session.lock().await;
        if session.fresh() {
            return Ok(Reader::SignedIn(self.signed_in(client)?));
        }
        let anonymous = client.anonymous()?;
        let Ok(Some(identity)) = self.identity(session.newest.as_ref()) else {
            return Ok(Reader::Anonymous(anonymous));
        };
        // Don't try the same cookie for every search.
        let same = |old: &SecretString| old.expose_secret() == identity.expose_secret();
        if session.expired.as_ref().is_some_and(same) {
            return Ok(Reader::Expired(anonymous));
        }
        match self.start(&mut session).await {
            Ok(()) => Ok(Reader::SignedIn(self.signed_in(client)?)),
            Err(error @ (Error::Blocked { .. } | Error::LimitReached { .. } | Error::State(_))) => {
                Err(error)
            }
            Err(Error::LoginRequired) => {
                session.expired = Some(identity);
                Ok(Reader::Expired(anonymous))
            }
            Err(_) => Ok(Reader::Expired(anonymous)),
        }
    }

    /// Upcoming appointments, or all past ones if `past` is set.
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
            // Doctolib may have ended the session early.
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
            // Doctolib may have ended the session early.
            Err(Error::LoginRequired) if old => {
                self.start(&mut session).await?;
                self.persons().await?
            }
            people => people?,
        };
        let zone = self.country.time_zone();
        let today = zone.to_datetime(Timestamp::now()).date();
        let people = people.iter().map(|person| person.shown(today));
        Ok(People {
            people: people.collect(),
        })
    }

    /// All past appointments. Requires an active session.
    async fn past(&self) -> Result<Appointments, Error> {
        let mut past = Vec::new();
        let (mut page, mut cursor) = (1, None);
        loop {
            let mut query = vec![("past", "true".to_owned()), ("page", page.to_string())];
            query.extend(cursor.map(|cursor| ("cursor", cursor)));
            let data = self.http.get::<Answer>(PATH, &query).await?.data;
            // Stop at an empty page, no matter what the metadata says.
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
            has_more: false,
        })
    }

    /// Upcoming appointments. Requires an active session.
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
            has_more: data.has_next_page.unwrap_or(false),
        })
    }

    fn own(&self, items: Vec<Item>) -> Vec<OwnAppointment> {
        let items = items.into_iter();
        items.map(|item| item.appointment(&self.http)).collect()
    }
}

fn elsewhere(path: &str) -> Error {
    Error::UnexpectedAnswer {
        path: path.to_owned(),
        reason: tr!(
            en: "the sign-in redirected to another site",
            de: "Die Anmeldung hat auf eine andere Website weitergeleitet",
            fr: "la connexion a redirigé vers un autre site",
            it: "l'accesso ha reindirizzato a un altro sito",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{ENV_NO_KEYCHAIN, ENV_SESSION_FILE};

    const VALUE: &str = "eyJhbGci.eyJleHAiOjE3OTg3NTYyMDB9.sig-na_ture";

    #[test]
    fn extracts_the_cookie_from_copied_text() {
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
    fn reads_the_expiry_of_a_token() {
        assert_eq!(end(&VALUE.into()).unwrap().as_second(), 1_798_756_200);
        for token in ["", "a.b.c", "a.eyJhIjoxfQ.c", "a.eyJleHAiOjB9.c"] {
            assert_eq!(end(&token.into()), None, "{token}");
        }
    }

    #[test]
    fn prefers_the_cookie_from_the_environment() {
        let from_in = |country: Country, session: &str, file: &str| {
            let env = |name: &str| {
                let value = match name {
                    ENV_SESSION => session,
                    ENV_SESSION_FILE => file,
                    // Never open the keychain.
                    ENV_NO_KEYCHAIN => "1",
                    _ => "",
                };
                Some(value.to_owned())
            };
            Login::from_env(&env, country)
        };
        let from = |session: &str, file: &str| from_in(Country::Germany, session, file);
        let login = |session: &str| from(session, "");
        assert!(matches!(login(VALUE), Login::Given(_)));
        assert!(!format!("{:?}", login(VALUE)).contains("eyJ"));
        assert!(matches!(login("nonsense"), Login::None));
        // The keychain is disabled.
        assert!(matches!(login(""), Login::None));
        // It comes before the file, which comes before the keychain.
        assert!(matches!(from(VALUE, "/nowhere/x"), Login::Given(_)));
        #[cfg(unix)]
        assert!(matches!(from("", "/nowhere/x"), Login::Keychain(_)));

        // A cookie is only sent to the site that issued it.
        for (site, issuer) in [("it", "it"), ("de", "de"), ("example", "de")] {
            let claims = format!(r#"{{"iss":"https://www.doctolib.{site}/authn/x"}}"#);
            let token = format!("eyJ.{}.x", BASE64_URL_SAFE_NO_PAD.encode(claims));
            for country in Country::ALL {
                let given = matches!(from_in(country, &token, ""), Login::Given(_));
                assert_eq!(given, country.code() == issuer, "{site}");
            }
        }
    }
}
