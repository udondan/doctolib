//! Doctolib client for searches, profiles and availability. Its requests look
//! like those of a desktop browser. It is anonymous unless
//! [`Account::reader`](crate::Account::reader) adds the user's session.

use std::path::PathBuf;

use crate::http::Http;
use crate::limit::Limits;
use crate::{Config, Country, Error};

/// Desktop browser `User-Agent` for requests to Doctolib.
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";

/// `User-Agent` for Nominatim, whose usage policy requires the application's
/// name.
pub const GEOCODER_USER_AGENT: &str = concat!(
    "doctolib/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);

/// Reads public data from Doctolib.
#[derive(Debug)]
pub struct Client {
    pub(crate) country: Country,
    pub(crate) doctolib: Http,
    pub(crate) geocoder: Http,
    /// File that caches geocoded locations.
    pub(crate) places: Option<PathBuf>,
    /// Directory that caches profiles.
    pub(crate) profiles: Option<PathBuf>,
    /// Whether to load profiles again even if they are cached.
    pub(crate) refresh: bool,
    /// The site the user is signed in to, with their session.
    session: Option<(Country, Http)>,
    config: Config,
}

impl Client {
    pub fn new(config: &Config) -> Result<Self, Error> {
        let geocoder = Limits {
            interval: config.limits.interval,
            ..Limits::NOMINATIM
        };
        Ok(Self {
            country: config.country,
            doctolib: Http::new(
                config,
                &config.base_url,
                USER_AGENT,
                config.limits,
                "requests.json",
            )?,
            geocoder: Http::new(
                config,
                &config.geocoder_url,
                GEOCODER_USER_AGENT,
                geocoder,
                "geocoder.json",
            )?,
            places: config.state_dir.as_ref().map(|dir| dir.join("places.json")),
            profiles: config.state_dir.as_ref().map(|dir| dir.join("profiles")),
            refresh: false,
            session: None,
            config: config.clone(),
        })
    }

    /// Returns the same client with the user's session.
    pub(crate) fn with_session(&self, country: Country, session: Http) -> Result<Self, Error> {
        let mut client = self.for_country(self.country)?;
        client.session = Some((country, session));
        client.for_country(self.country)
    }

    /// Returns the same client without the user's session.
    pub(crate) fn anonymous(&self) -> Result<Self, Error> {
        let mut client = self.for_country(self.country)?;
        client.session = None;
        client.for_country(self.country)
    }

    /// Fails if Doctolib refused a request recently, so nothing may be sent.
    /// For other programs that contact Doctolib, such as a sign-in window.
    pub fn check_allowed(&self) -> Result<(), Error> {
        self.doctolib.limiter().check()
    }

    /// Stops all requests for a while, because Doctolib refused one sent by
    /// another program. Returns the error to report.
    pub fn refused(&self) -> Error {
        self.doctolib.limiter().block(None)
    }

    /// Whether requests include the user's session. It's only used for the site
    /// they signed in to.
    pub fn is_signed_in(&self) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|(country, _)| *country == self.country)
    }

    /// Returns a client for another country that shares this one's rate
    /// limits. The user's session is only used for the site they signed in to.
    pub fn for_country(&self, country: Country) -> Result<Self, Error> {
        let config = self.config.for_country(country);
        let session = self.session.clone();
        let doctolib = match &session {
            Some((own, session)) if country == *own => session.clone(),
            _ => self.doctolib.with(&config, &config.base_url, USER_AGENT)?,
        };
        Ok(Self {
            country,
            doctolib,
            session,
            geocoder: self
                .geocoder
                .with(&config, &config.geocoder_url, GEOCODER_USER_AGENT)?,
            places: self.places.clone(),
            profiles: self.profiles.clone(),
            refresh: self.refresh,
            config,
        })
    }
}
