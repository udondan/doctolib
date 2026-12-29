//! The countries whose Doctolib the client can talk to.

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

    /// The `Accept-Language` of a browser in the country.
    pub(crate) fn accept_language(self) -> &'static str {
        match self {
            Self::Germany => "de-DE,de;q=0.9,en;q=0.8",
        }
    }
}
