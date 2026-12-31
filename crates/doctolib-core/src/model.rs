//! Data returned by the client, serialized as JSON or YAML.

use jiff::Timestamp;
use jiff::civil::Date;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::age::AgeLimit;
use crate::{Age, Error, Gender, Hours, Insurance, Weekday, tr};

/// Results of a lookup by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Lookup {
    /// Matching specialties.
    pub specialties: Vec<SpecialtyName>,
    /// Practitioners and practices with a matching name, anywhere in the
    /// country.
    pub profiles: Vec<Profile>,
}

/// A medical specialty, e.g. dentistry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SpecialtyName {
    /// The identifier used in searches, e.g. `zahnmedizin`.
    pub slug: String,
    pub name: String,
}

/// A practitioner or practice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Profile {
    /// Full name including title.
    pub name: String,
    /// A practitioner's specialty, or the type of practice.
    pub kind: Option<String>,
    pub city: Option<String>,
    /// Doctolib profile page, where appointments can be booked.
    pub url: Option<String>,
}

/// A location from OpenStreetMap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Location {
    /// Name including the region, e.g. `Musterstadt, Hessen, Deutschland`.
    pub name: String,
    /// Name only, e.g. `Musterstadt`. Doctolib recognizes towns by name and
    /// returns more results than for the area alone.
    pub town: String,
    pub latitude: f64,
    pub longitude: f64,
    /// The search area.
    pub area: Area,
}

/// Boundaries of an area in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Area {
    pub south: f64,
    pub north: f64,
    pub west: f64,
    pub east: f64,
}

/// One page of search results.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Search {
    /// The specialty that was searched for.
    pub specialty: SpecialtyName,
    pub location: Location,
    /// Total number of results across all pages.
    pub total: u64,
    /// Page number, starting at 1.
    pub page: u32,
    /// The requested gender. Doctolib doesn't support this filter, so `total`
    /// counts everyone and `results` only contains the matches on this page.
    pub gender: Option<Gender>,
    /// The requested radius in km. `total` includes results outside it,
    /// `results` only those on this page that are within it.
    pub radius: Option<u32>,
    /// Number of results on this page hidden by the user's blocklist.
    pub blocked: usize,
    pub results: Vec<SearchResult>,
}

/// A practitioner or practice at a specific address.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SearchResult {
    /// Full name including title.
    pub name: String,
    pub specialty: Option<String>,
    /// Gender of the practitioner. `None` for practices or if unknown.
    pub gender: Option<Gender>,
    pub address: Address,
    /// Straight-line distance from the search location in km. For a town,
    /// measured from its center.
    pub distance: Option<f64>,
    /// Language codes, e.g. `de`.
    pub languages: Vec<String>,
    /// How the practice works with public health insurance. In France, a
    /// sector such as `contracted_1`. In Germany,
    /// `akzeptiert_gesetzlich_versicherte_patient` if it accepts publicly
    /// insured patients. `None` if unknown.
    pub sector: Option<String>,
    /// Whether video consultations are available.
    pub telehealth: bool,
    /// The appointment type Doctolib suggests for this search. `None` if
    /// online booking isn't available.
    pub appointment_type: Option<MatchedType>,
    pub practice_id: Option<u64>,
    /// Doctolib profile page, where appointments can be booked.
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Address {
    pub street: Option<String>,
    pub zipcode: Option<String>,
    pub city: Option<String>,
}

impl Address {
    /// Parses an address such as `Musterweg 1, 12345 Musterstadt`.
    pub fn parse(text: &str) -> Option<Self> {
        let (street, town) = text.trim().rsplit_once(',')?;
        let (zipcode, city) = town.trim().split_once(' ')?;
        let part = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        let digits = zipcode.len() == 5 && zipcode.chars().all(|c| c.is_ascii_digit());
        digits.then_some(Self {
            street: Some(part(street)?),
            zipcode: part(zipcode),
            city: Some(part(city)?),
        })
    }
}

/// The appointment type that matches a search.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct MatchedType {
    pub id: u64,
    pub name: String,
    pub new_patients: Option<bool>,
    /// Price, mostly given in Italy.
    pub price: Option<Price>,
    /// Calendars that offer this type.
    pub agenda_ids: Vec<u64>,
}

/// A price in euros.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, JsonSchema)]
pub struct Price {
    pub from: f64,
    /// Upper end of the price range. Same as `from` for fixed prices, `None`
    /// if unknown.
    pub to: Option<f64>,
}

/// A profile with its practices and appointment types.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ProfileDetails {
    /// Doctolib's ID for the profile.
    pub id: Option<u64>,
    /// Name including title.
    pub name: String,
    pub specialty: Option<String>,
    /// Doctolib profile page, where appointments can be booked.
    pub url: String,
    /// Codes of the languages spoken, e.g. `de`. Empty if not specified.
    pub languages: Vec<String>,
    pub website: Option<String>,
    /// The practice's own description.
    pub description: Option<String>,
    /// Why opening hours, languages and other details are missing, if Doctolib
    /// didn't return them.
    pub details_error: Option<String>,
    pub practices: Vec<Practice>,
    pub appointment_types: Vec<AppointmentType>,
    /// Whether some slots may need to be confirmed by the practice.
    #[serde(skip)]
    pub on_request: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Practice {
    pub ids: Vec<u64>,
    pub name: Option<String>,
    pub address: Address,
    pub phone: Option<String>,
    /// Accepted payment methods. Rarely specified.
    pub payment: Vec<String>,
    /// Opening hours by day. Appointments may be available at other times.
    pub opening_hours: Vec<Opening>,
    /// Nearby transit stops and their lines.
    pub stations: Vec<String>,
    /// Notes on the floor, parking and accessibility, in the local language.
    pub access: Vec<String>,
}

/// Opening hours on one day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Opening {
    pub day: Weekday,
    /// Time ranges, e.g. `08:00-12:00`.
    pub ranges: Vec<String>,
}

/// An appointment type that can be booked online.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct AppointmentType {
    pub id: u64,
    pub name: String,
    /// Accepted insurance types: `public`, `private`. Empty if not specified.
    pub insurances: Vec<String>,
    /// Price, mostly given in Italy.
    pub price: Option<Price>,
    /// Calendars that offer this type.
    pub agenda_ids: Vec<u64>,
    /// Practices these calendars belong to.
    pub practice_ids: Vec<u64>,
    /// Calendars that don't accept a certain insurance, even though others for
    /// this type do.
    pub closed: Vec<Closed>,
    /// Calendars that don't accept new patients.
    pub closed_to_new_patients: Vec<Closed>,
    /// Age limits. Calendars without one accept all ages.
    pub ages: Vec<AgeLimit>,
}

impl AppointmentType {
    /// Calendars this patient can book. `None` for the insurance means any.
    pub fn calendars(
        &self,
        insurance: Option<Insurance>,
        new_patient: bool,
        age: Option<Age>,
    ) -> Vec<u64> {
        let refused = |id: u64, own: Insurance| {
            let mut limits = self.ages.iter().filter(|limit| {
                let sector = limit.insurance.as_deref();
                sector.is_none_or(|name| name == own.name()) && limit.agenda_ids.contains(&id)
            });
            age.is_some_and(|age| limits.any(|limit| limit.excludes(age)))
        };
        let shut = |list: &[Closed], id: u64, insurance: Insurance| {
            list.iter().any(|closed| {
                let name = closed.insurance.as_deref();
                name.is_none_or(|name| name == insurance.name()) && closed.agenda_ids.contains(&id)
            })
        };
        let accepted = |other: &Insurance| {
            let named = self.insurances.iter().any(|name| name == other.name());
            insurance.map_or(named || self.insurances.is_empty(), |own| own == *other)
        };
        let mut patients = vec![Insurance::Public, Insurance::Private];
        patients.retain(accepted);
        let open = |id: &u64| {
            patients.iter().any(|own| {
                let new = new_patient && shut(&self.closed_to_new_patients, *id, *own);
                !new && !refused(*id, *own) && !shut(&self.closed, *id, *own)
            })
        };
        self.agenda_ids.iter().copied().filter(open).collect()
    }
}

/// Calendars that some patients can't book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Closed {
    /// `public` or `private` if this only applies to that insurance.
    pub insurance: Option<String>,
    pub agenda_ids: Vec<u64>,
}

/// Available appointments of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Slots {
    /// Name of the practitioner or practice.
    pub name: String,
    pub appointment_type: TypeName,
    /// First day covered.
    #[schemars(with = "String")]
    pub from: Date,
    /// Number of days covered.
    pub days: u32,
    /// Available start times in the practice's local time.
    pub slots: Vec<String>,
    /// Substitutes who cover for the practitioner at some of these times.
    pub substitutes: Vec<Substitute>,
    /// Start times that can only be requested on the website. The practice
    /// then accepts or declines the request.
    pub requests: Vec<String>,
    /// The requested hours and weekdays. Other times are left out.
    pub hours: Option<Hours>,
    /// First available start time after this period, if known.
    pub next_slot: Option<String>,
    /// True if the practice hasn't opened these days for booking yet, as
    /// opposed to being fully booked.
    pub not_yet_open: bool,
    /// Doctolib profile page, where appointments can be booked.
    pub url: String,
}

/// Someone covering for the practitioner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Substitute {
    pub name: String,
    /// Start times of the appointments they cover.
    pub slots: Vec<String>,
}

/// An appointment type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct TypeName {
    pub id: u64,
    pub name: String,
}

/// The earliest available appointments for a specialty at a location.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Earliest {
    /// The specialty that was searched for.
    pub specialty: SpecialtyName,
    pub location: Location,
    /// Number of practitioners checked.
    pub checked: usize,
    /// Number of practitioners found: those with availability within `within`
    /// days, or all of them if that is `null`.
    pub total: u64,
    pub within: Option<u32>,
    /// The requested gender. Doctolib doesn't support this filter, so `total`
    /// counts everyone.
    pub gender: Option<Gender>,
    /// The requested radius in km. `total` includes results outside it.
    pub radius: Option<u32>,
    /// The requested insurance type.
    pub insurance: Option<Insurance>,
    /// Whether only appointments open to new patients are included.
    pub new_patient: bool,
    /// The requested age, e.g. `6 years`.
    pub age: Option<String>,
    /// The requested appointment types. Empty if Doctolib's suggestion was
    /// used.
    pub appointment_types: Vec<String>,
    /// The requested hours and weekdays. Appointments at other times are
    /// ignored.
    pub hours: Option<Hours>,
    /// Last day searched, if hours or weekdays were requested. Practitioners
    /// without a result may still have a match after that.
    #[schemars(with = "Option<String>")]
    pub until: Option<Date>,
    /// Distance in km to the farthest practitioner checked, if some weren't.
    /// Anyone farther away may be missing for that reason alone.
    #[serde(skip)]
    pub reach: Option<f64>,
    /// Number of practitioners checked who don't offer a matching appointment
    /// type, or not for this insurance, age or new patients.
    pub excluded: usize,
    /// Number of practitioners skipped because of the user's blocklist.
    pub blocked: usize,
    /// Whether everyone who could have the earliest appointment was checked.
    /// If not, someone else may have an earlier one.
    pub complete: bool,
    /// The earliest appointment of each practitioner who has one, sorted by
    /// time.
    pub appointments: Vec<Appointment>,
}

/// A practitioner's earliest available appointment.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Appointment {
    /// Start time in the practice's local time.
    pub time: String,
    /// Substitute covering for the practitioner. `None` if there is none or
    /// it's unknown, which is usually the case for later dates.
    pub substitute: Option<String>,
    /// True if the appointment can only be requested on the website. The
    /// practice then accepts or declines the request.
    pub on_request: bool,
    pub practitioner: SearchResult,
}

/// Appointments in the user's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Appointments {
    /// Upcoming appointments that are confirmed.
    pub confirmed: Vec<OwnAppointment>,
    /// Requested appointments the practice hasn't confirmed yet.
    pub pending: Vec<OwnAppointment>,
    /// Past appointments, most recent first. Only included on request, in
    /// which case the other lists are empty.
    pub past: Vec<OwnAppointment>,
    /// Whether Doctolib has more upcoming appointments than listed here.
    pub has_more: bool,
}

impl Appointments {
    /// Keeps only appointments for this patient. The name must match in whole
    /// words.
    pub fn only_for(mut self, name: &str) -> Result<Self, Error> {
        if name.trim().is_empty() {
            return Err(Error::InvalidInput(tr!(
                en: "the name is empty",
                de: "Der Name ist leer",
                fr: "le nom est vide",
                it: "il nome è vuoto",
            )));
        }
        let fits = |own: &OwnAppointment| called(own.patient.as_deref(), name);
        for list in [&mut self.confirmed, &mut self.pending, &mut self.past] {
            list.retain(fits);
        }
        Ok(self)
    }
}

/// Whether a person's name contains all words of `name`.
pub(crate) fn called(person: Option<&str>, name: &str) -> bool {
    let person = person.unwrap_or_default().to_lowercase();
    let name = name.to_lowercase();
    name.split_whitespace()
        .all(|word| person.split_whitespace().any(|part| part == word))
}

/// Documents in the user's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Documents {
    pub documents: Vec<Document>,
}

/// A document in the user's account, without its contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Document {
    /// ID for downloading the document.
    pub id: String,
    /// When it was shared or uploaded.
    pub created: String,
    /// Doctolib's name for the document type, e.g. `prescription`.
    pub kind: Option<String>,
    pub title: Option<String>,
    /// Who shared it.
    pub from: Option<String>,
    /// The patient it belongs to.
    pub patient: Option<String>,
    /// MIME type, e.g. `application/pdf`.
    pub content_type: Option<String>,
    /// Whether it hasn't been opened yet.
    pub unread: bool,
    /// Whether the user uploaded it themselves.
    pub uploaded: bool,
    /// Location of the file.
    #[serde(skip)]
    pub path: Option<String>,
}

/// An appointment in the user's account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OwnAppointment {
    /// ID for canceling the appointment.
    pub id: Option<String>,
    /// Start time in the practice's local time.
    pub start: String,
    pub end: Option<String>,
    /// Name of the practitioner or practice.
    pub practitioner: String,
    pub specialty: Option<String>,
    /// Substitute covering for the practitioner.
    pub substitute: Option<String>,
    /// Appointment type, if known.
    pub appointment_type: Option<String>,
    /// The patient.
    pub patient: Option<String>,
    /// Address of the practice.
    pub address: Option<Address>,
    pub canceled: bool,
    /// Whether the practice still has to confirm it.
    pub pending: bool,
    /// The practitioner's Doctolib profile.
    pub url: Option<String>,
}

/// People in the account who appointments can be booked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct People {
    pub people: Vec<Person>,
}

/// A person in the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Person {
    pub name: String,
    /// Whether this person owns the account.
    pub account_holder: bool,
    pub insurance: Option<Insurance>,
    /// Age in years.
    pub age: Option<u32>,
}

/// Details of a reserved appointment before it's booked.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BookingPlan {
    /// Start time in the practice's local time.
    pub start: String,
    /// Name of the practitioner or practice.
    pub name: String,
    pub address: Address,
    pub appointment_type: TypeName,
    /// The patient.
    pub patient: String,
    /// The patient's address, if the practice requires it.
    pub patient_address: Option<Address>,
    pub new_patient: bool,
    pub insurance: Option<Insurance>,
    pub price: Option<Price>,
    /// Whether this only sends a request, which the practice then accepts or
    /// declines.
    pub on_request: bool,
    /// Substitute covering for the practitioner.
    pub substitute: Option<String>,
    /// Notices from the practice.
    pub notices: Vec<String>,
    /// Doctolib profile page.
    pub url: String,
}

/// Result of a successful sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SignedIn {
    pub signed_in: bool,
}

/// Machine-readable error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ErrorBody {
    pub error: String,
    /// Stable identifier of the error, e.g. `blocked`.
    pub status: String,
    /// When requests are allowed again, for errors caused by rate limits.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub retry_after: Option<Timestamp>,
    /// Valid choices, for errors about an ambiguous or unknown choice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}
