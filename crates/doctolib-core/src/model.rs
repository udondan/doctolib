//! What the client returns, for output as JSON or YAML.

use jiff::Timestamp;
use serde::Serialize;

/// What a text can be searched with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Keywords {
    /// The specialities that fit the text.
    pub keywords: Vec<Keyword>,
    /// The practitioners and practices whose name fits the text, anywhere in
    /// the country.
    pub profiles: Vec<Profile>,
}

/// A speciality, like dentists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Keyword {
    /// The name to search with, like `zahnmedizin`.
    pub slug: String,
    pub name: String,
}

/// A practitioner or a practice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Profile {
    /// The name, with title and first name.
    pub name: String,
    /// The speciality of a practitioner or the kind of a practice.
    pub kind: Option<String>,
    pub city: Option<String>,
    /// The page on Doctolib, where appointments are booked.
    pub url: Option<String>,
}

/// An error for machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ErrorBody {
    pub error: String,
    /// A stable name of the kind of error, like `blocked`.
    pub status: String,
    /// When requests are allowed again, if the error is about that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<Timestamp>,
}
