//! Client configuration: the country and where to keep state.

use std::path::PathBuf;
use std::time::Duration;

use crate::limit::Limits;
use crate::{Country, dirs};

/// Overrides Doctolib's base URL, for tests.
pub const ENV_BASE_URL: &str = "DOCTOLIB_BASE_URL";

/// Overrides Nominatim's base URL, for tests.
pub const ENV_GEOCODER_URL: &str = "DOCTOLIB_GEOCODER_URL";

#[derive(Debug, Clone)]
pub struct Config {
    pub country: Country,
    pub base_url: String,
    /// The Nominatim server used for geocoding.
    pub geocoder_url: String,
    pub timeout: Duration,
    /// Rate limits for requests to Doctolib.
    pub limits: Limits,
    /// Directory for request timestamps, which let all processes share the
    /// rate limits. `None` keeps them in memory.
    pub state_dir: Option<PathBuf>,
}

impl Config {
    /// Default configuration with overrides from the environment variables
    /// that `env` returns.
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

    /// The same configuration for another country. Overridden URLs stay in
    /// place.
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
    fn uses_default_urls_unless_overridden() {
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
