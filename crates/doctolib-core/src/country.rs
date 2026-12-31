//! Countries with a supported Doctolib site.

use jiff::tz::TimeZone;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::{Area, Location};

/// A country with its own Doctolib site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub enum Country {
    /// Germany, <https://www.doctolib.de>.
    #[default]
    #[serde(rename = "de")]
    Germany,
    /// France, <https://www.doctolib.fr>.
    #[serde(rename = "fr")]
    France,
    /// Italy, <https://www.doctolib.it>.
    #[serde(rename = "it")]
    Italy,
}

impl Country {
    /// All supported countries.
    pub const ALL: [Self; 3] = [Self::Germany, Self::France, Self::Italy];

    /// Country code, e.g. `de`. Doubles as the language code.
    pub fn code(self) -> &'static str {
        match self {
            Self::Germany => "de",
            Self::France => "fr",
            Self::Italy => "it",
        }
    }

    /// Looks up a country by its code, e.g. `de`.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|country| country.code() == code)
    }

    /// The country a Doctolib URL belongs to.
    pub fn of_url(url: &str) -> Option<Self> {
        let url = reqwest::Url::parse(url.trim()).ok()?;
        let host = url.host_str()?;
        let host = host.strip_prefix("www.").unwrap_or(host);
        Self::from_code(host.strip_prefix("doctolib.")?)
    }

    /// Base URL of the site.
    pub fn base_url(self) -> &'static str {
        match self {
            Self::Germany => "https://www.doctolib.de",
            Self::France => "https://www.doctolib.fr",
            Self::Italy => "https://www.doctolib.it",
        }
    }

    /// The entire country as a search area.
    pub(crate) fn location(self) -> Location {
        let (name, latitude, longitude, [south, north, west, east]) = match self {
            Self::Germany => ("Deutschland", 51.2, 10.4, [47.2, 55.1, 5.8, 15.1]),
            Self::France => ("France", 46.6, 2.4, [41.3, 51.1, -5.2, 9.6]),
            Self::Italy => ("Italia", 42.5, 12.5, [35.4, 47.1, 6.6, 18.6]),
        };
        Location {
            name: name.to_owned(),
            town: name.to_owned(),
            latitude,
            longitude,
            area: Area {
                south,
                north,
                west,
                east,
            },
        }
    }

    /// Time zone of the practices.
    pub(crate) fn time_zone(self) -> TimeZone {
        let name = match self {
            Self::Germany => "Europe/Berlin",
            Self::France => "Europe/Paris",
            Self::Italy => "Europe/Rome",
        };
        TimeZone::get(name).expect("time zones are bundled with the binary")
    }

    /// `Accept-Language` header of a browser in this country. Doctolib only
    /// recognizes specialties in this language.
    pub(crate) fn accept_language(self) -> &'static str {
        match self {
            Self::Germany => "de-DE,de;q=0.9,en;q=0.8",
            Self::France => "fr-FR,fr;q=0.9,en;q=0.8",
            Self::Italy => "it-IT,it;q=0.9,en;q=0.8",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_every_country() {
        for country in Country::ALL {
            assert_eq!(Country::from_code(country.code()), Some(country));
            assert_eq!(Country::of_url(country.base_url()), Some(country));
            assert!(country.accept_language().starts_with(country.code()));
            assert!(country.time_zone().iana_name().is_some());
            let Area {
                south,
                north,
                west,
                east,
            } = country.location().area;
            let location = country.location();
            assert!((south..north).contains(&location.latitude));
            assert!((west..east).contains(&location.longitude));
        }
        assert_eq!(Country::from_code("at"), None);
    }

    #[test]
    fn detects_the_country_of_a_url() {
        let page = " https://www.doctolib.fr/dentiste/lyon/erika-muster?pid=practice-1";
        assert_eq!(Country::of_url(page), Some(Country::France));
        assert_eq!(
            Country::of_url("https://doctolib.it/x"),
            Some(Country::Italy)
        );
        for other in [
            "/dentiste/lyon",
            "https://example.org/doctolib.fr",
            "https://my-doctolib.fr",
            "https://doctolib.at",
        ] {
            assert_eq!(Country::of_url(other), None, "{other}");
        }
    }
}
