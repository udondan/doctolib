//! What the client needs to know: the country, and where its state is.

use std::path::PathBuf;
use std::time::Duration;

use crate::limit::Limits;
use crate::{Country, dirs};

/// The variable that replaces the address of Doctolib, for tests.
pub const ENV_BASE_URL: &str = "DOCTOLIB_BASE_URL";

/// The variable that replaces the address of Nominatim, for tests.
pub const ENV_GEOCODER_URL: &str = "DOCTOLIB_GEOCODER_URL";

#[derive(Debug, Clone)]
pub struct Config {
    pub country: Country,
    pub base_url: String,
    /// The Nominatim that finds places.
    pub geocoder_url: String,
    pub timeout: Duration,
    /// The limits of the requests to Doctolib.
    pub limits: Limits,
    /// Where the times of the requests are stored, so that all processes
    /// share the limits. `None` keeps them in memory.
    pub state_dir: Option<PathBuf>,
}

impl Config {
    /// The defaults, with the environment variables `env` returns applied.
    pub fn new(country: Country, env: &impl Fn(&str) -> Option<String>) -> Self {
        let url = |name, default: &str| {
            env(name)
                .filter(|url| !url.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        Self {
            country,
            base_url: url(ENV_BASE_URL, country.base_url()),
            geocoder_url: url(ENV_GEOCODER_URL, "https://nominatim.openstreetmap.org"),
            timeout: Duration::from_secs(20),
            limits: Limits::DOCTOLIB,
            state_dir: dirs::state(),
        }
    }

    /// The same for another country. A replaced address stays.
    #[must_use]
    pub fn for_country(&self, country: Country) -> Self {
        let mut config = self.clone();
        if self.base_url == self.country.base_url() {
            country.base_url().clone_into(&mut config.base_url);
        }
        config.country = country;
        config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_usual_addresses_unless_replaced() {
        let urls = |value: Option<&str>| {
            let config = Config::new(Country::Germany, &|_| value.map(str::to_owned));
            (config.base_url, config.geocoder_url)
        };
        let usual = (
            "https://www.doctolib.de".to_owned(),
            "https://nominatim.openstreetmap.org".to_owned(),
        );
        assert_eq!(urls(None), usual);
        assert_eq!(urls(Some("")), usual);
        let config = Config::new(Country::Germany, &|_| None);
        let french = config.for_country(Country::France);
        assert_eq!(french.base_url, "https://www.doctolib.fr");
        assert_eq!(french.country, Country::France);
        let test = "http://127.0.0.1:1".to_owned();
        let replaced = Config::new(Country::Germany, &|_| Some(test.clone()));
        assert_eq!(replaced.for_country(Country::Italy).base_url, test);
        assert_eq!(urls(Some(&test)), (test.clone(), test));
    }
}
