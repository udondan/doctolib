//! The countries whose Doctolib the client can talk to.

use jiff::tz::TimeZone;

use crate::model::{Area, Place};

/// A country with its own Doctolib site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Country {
    /// Germany, <https://www.doctolib.de>.
    #[default]
    Germany,
}

impl Country {
    /// The address of the site.
    pub fn base_url(self) -> &'static str {
        match self {
            Self::Germany => "https://www.doctolib.de",
        }
    }

    /// The code of the country, like `de`.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Germany => "de",
        }
    }

    /// The whole country.
    pub(crate) fn place(self) -> Place {
        match self {
            Self::Germany => Place {
                name: "Deutschland".to_owned(),
                town: "Deutschland".to_owned(),
                latitude: 51.2,
                longitude: 10.4,
                area: Area {
                    south: 47.2,
                    north: 55.1,
                    west: 5.8,
                    east: 15.1,
                },
            },
        }
    }

    /// The time zone of the practices.
    pub(crate) fn time_zone(self) -> TimeZone {
        let name = match self {
            Self::Germany => "Europe/Berlin",
        };
        TimeZone::get(name).expect("the time zones are part of the binary")
    }

    /// The language of the site.
    pub(crate) fn locale(self) -> &'static str {
        match self {
            Self::Germany => "de",
        }
    }

    /// The `Accept-Language` of a browser in the country.
    pub(crate) fn accept_language(self) -> &'static str {
        match self {
            Self::Germany => "de-DE,de;q=0.9,en;q=0.8",
        }
    }
}
