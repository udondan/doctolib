//! Anonymous Doctolib client. It uses no login and no cookies, and its
//! requests look like those of a desktop browser.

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
            config: config.clone(),
        })
    }

    /// Returns a client for another country that shares this one's rate
    /// limits.
    pub fn for_country(&self, country: Country) -> Result<Self, Error> {
        let config = self.config.for_country(country);
        Ok(Self {
            country,
            doctolib: self.doctolib.with(&config, &config.base_url, USER_AGENT)?,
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
