//! The client of Doctolib, without a login and without cookies. Its requests
//! look like those of a desktop browser.

use std::path::PathBuf;

use crate::http::Http;
use crate::limit::Limits;
use crate::{Config, Country, Error};

/// The `User-Agent` of a desktop browser, for Doctolib.
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";

/// The `User-Agent` for Nominatim, whose usage policy wants the name of the
/// application.
pub const GEOCODER_USER_AGENT: &str = concat!(
    "doctolib/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);

/// Reads Doctolib.
#[derive(Debug)]
pub struct Client {
    pub(crate) country: Country,
    pub(crate) doctolib: Http,
    pub(crate) geocoder: Http,
    /// Where the places that were looked up are stored.
    pub(crate) places: Option<PathBuf>,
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
            config: config.clone(),
        })
    }

    /// A client for another country, which shares the limits with this one.
    pub fn for_country(&self, country: Country) -> Result<Self, Error> {
        let config = self.config.for_country(country);
        Ok(Self {
            country,
            doctolib: self.doctolib.with(&config, &config.base_url, USER_AGENT)?,
            geocoder: self
                .geocoder
                .with(&config, &config.geocoder_url, GEOCODER_USER_AGENT)?,
            places: self.places.clone(),
            config,
        })
    }
}
