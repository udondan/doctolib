//! What the client needs to know: the country, and where its state is.

use std::path::PathBuf;
use std::time::Duration;

use crate::limit::Limits;
use crate::{Country, dirs};

/// The variable that replaces the address of Doctolib, for tests.
pub const ENV_BASE_URL: &str = "DOCTOLIB_BASE_URL";

#[derive(Debug, Clone)]
pub struct Config {
    pub country: Country,
    pub base_url: String,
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
        Self {
            country,
            base_url: env(ENV_BASE_URL)
                .filter(|url| !url.is_empty())
                .unwrap_or_else(|| country.base_url().to_owned()),
            timeout: Duration::from_secs(20),
            limits: Limits::DOCTOLIB,
            state_dir: dirs::state(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_address_of_the_country_unless_replaced() {
        let base_url = |value: Option<&str>| {
            Config::new(Country::Germany, &|name| {
                assert_eq!(name, ENV_BASE_URL);
                value.map(str::to_owned)
            })
            .base_url
        };
        assert_eq!(base_url(None), "https://www.doctolib.de");
        assert_eq!(base_url(Some("")), "https://www.doctolib.de");
        assert_eq!(base_url(Some("http://127.0.0.1:1")), "http://127.0.0.1:1");
    }
}
