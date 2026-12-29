//! What the client returns, for output as JSON or YAML.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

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

/// A place on the map, from OpenStreetMap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// The name with its region, like `Musterstadt, Hessen, Deutschland`.
    pub name: String,
    /// The name alone, like `Musterstadt`. Doctolib knows towns by it and
    /// finds more than in the area alone.
    pub town: String,
    pub latitude: f64,
    pub longitude: f64,
    /// The area that is searched.
    pub area: Area,
}

/// The borders of an area, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub south: f64,
    pub north: f64,
    pub west: f64,
    pub east: f64,
}

/// One page of the practitioners and practices at a place.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Search {
    /// The speciality that was searched.
    pub speciality: Keyword,
    pub place: Place,
    /// How many there are on all pages.
    pub total: u64,
    /// The number of the page, from 1.
    pub page: u32,
    pub results: Vec<SearchResult>,
}

/// A practitioner or a practice at an address.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchResult {
    /// The name, with title and first name.
    pub name: String,
    pub speciality: Option<String>,
    pub address: Address,
    /// Codes like `de`.
    pub languages: Vec<String>,
    /// Whether video consultations can be booked.
    pub telehealth: bool,
    /// The kind of appointment that fits the search. `None` if none can be
    /// booked online.
    pub visit_reason: Option<MatchedReason>,
    pub practice_id: Option<u64>,
    /// The page on Doctolib, where appointments are booked.
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Address {
    pub street: Option<String>,
    pub zipcode: Option<String>,
    pub city: Option<String>,
}

/// The kind of appointment that fits a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MatchedReason {
    pub id: u64,
    pub name: String,
    pub new_patients: Option<bool>,
    /// The calendars with its appointments.
    pub agenda_ids: Vec<u64>,
}

/// The practices and the kinds of appointments of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileDetails {
    /// The name, with the title.
    pub name: String,
    pub speciality: Option<String>,
    /// The page on Doctolib, where appointments are booked.
    pub url: String,
    pub practices: Vec<Practice>,
    pub visit_reasons: Vec<VisitReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Practice {
    pub ids: Vec<u64>,
    pub name: Option<String>,
    pub address: Address,
    pub phone: Option<String>,
}

/// A kind of appointment that can be booked online.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VisitReason {
    pub id: u64,
    pub name: String,
    /// The insurances it can be booked with: `public`, `private`. Empty if
    /// Doctolib does not say.
    pub insurances: Vec<String>,
    /// The calendars with its appointments.
    pub agenda_ids: Vec<u64>,
    /// The practices with these calendars.
    pub practice_ids: Vec<u64>,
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
