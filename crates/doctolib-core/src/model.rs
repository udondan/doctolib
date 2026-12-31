//! What the client returns, for output as JSON or YAML.

use jiff::Timestamp;
use jiff::civil::Date;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::age::AgeLimit;
use crate::{Age, Error, Gender, Hours, Insurance, Weekday};

/// What a text can be searched with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Keywords {
    /// The specialities that fit the text.
    pub keywords: Vec<Keyword>,
    /// The practitioners and practices whose name fits the text, anywhere in
    /// the country.
    pub profiles: Vec<Profile>,
}

/// A speciality, like dentists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Keyword {
    /// The name to search with, like `zahnmedizin`.
    pub slug: String,
    pub name: String,
}

/// A practitioner or a practice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Area {
    pub south: f64,
    pub north: f64,
    pub west: f64,
    pub east: f64,
}

/// One page of the practitioners and practices at a place.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Search {
    /// The speciality that was searched.
    pub speciality: Keyword,
    pub place: Place,
    /// How many there are on all pages.
    pub total: u64,
    /// The number of the page, from 1.
    pub page: u32,
    /// The gender that was asked for. Doctolib does not filter by it, so
    /// `total` counts everybody, and `results` has only those of this page
    /// who fit.
    pub gender: Option<Gender>,
    /// The radius in km that was asked for. `total` counts those outside too,
    /// and `results` has only those of this page within it.
    pub radius: Option<u32>,
    /// How many results of this page are left out, since the user blocked
    /// them.
    pub blocked: usize,
    pub results: Vec<SearchResult>,
}

/// A practitioner or a practice at an address.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SearchResult {
    /// The name, with title and first name.
    pub name: String,
    pub speciality: Option<String>,
    /// The gender of the practitioner. `None` for a practice, or if Doctolib
    /// does not say.
    pub gender: Option<Gender>,
    pub address: Address,
    /// How far it is from the place of the search in km, as the crow flies.
    /// For a town, that is its center.
    pub distance: Option<f64>,
    /// Codes like `de`.
    pub languages: Vec<String>,
    /// The contract with the public health insurance. In France a sector
    /// like `contracted_1`, in Germany
    /// `akzeptiert_gesetzlich_versicherte_patient` if patients with it are
    /// accepted. `None` if Doctolib does not say.
    pub sector: Option<String>,
    /// Whether video consultations can be booked.
    pub telehealth: bool,
    /// The kind of appointment that fits the search. `None` if none can be
    /// booked online.
    pub visit_reason: Option<MatchedReason>,
    pub practice_id: Option<u64>,
    /// The page on Doctolib, where appointments are booked.
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Address {
    pub street: Option<String>,
    pub zipcode: Option<String>,
    pub city: Option<String>,
}

impl Address {
    /// Reads an address like `Musterweg 1, 12345 Musterstadt`.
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

/// The kind of appointment that fits a search.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct MatchedReason {
    pub id: u64,
    pub name: String,
    pub new_patients: Option<bool>,
    /// What it costs, mostly in Italy.
    pub price: Option<Price>,
    /// The calendars with its appointments.
    pub agenda_ids: Vec<u64>,
}

/// A price in euros.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, JsonSchema)]
pub struct Price {
    pub from: f64,
    /// The highest price, the same as `from` if it is fixed. `None` if
    /// Doctolib does not name one.
    pub to: Option<f64>,
}

/// The practices and the kinds of appointments of a profile.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ProfileDetails {
    /// Its number on Doctolib.
    pub id: Option<u64>,
    /// The name, with the title.
    pub name: String,
    pub speciality: Option<String>,
    /// The page on Doctolib, where appointments are booked.
    pub url: String,
    /// The languages they speak, codes like `de`. Empty if they do not say.
    pub languages: Vec<String>,
    pub website: Option<String>,
    /// How they describe themselves, in their own words.
    pub description: Option<String>,
    /// Why there are no opening hours, languages and other details, if Doctolib
    /// did not send them.
    pub details_missing: Option<String>,
    pub practices: Vec<Practice>,
    pub visit_reasons: Vec<VisitReason>,
    /// Whether there can be appointments that the practice has to confirm.
    #[serde(skip)]
    pub on_request: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Practice {
    pub ids: Vec<u64>,
    pub name: Option<String>,
    pub address: Address,
    pub phone: Option<String>,
    /// The ways to pay that it names. Few practices do.
    pub payment: Vec<String>,
    /// The days on which it is open. Appointments can be at other times.
    pub opening_hours: Vec<Opening>,
    /// Stations nearby with their lines.
    pub stations: Vec<String>,
    /// Hints like the floor, parking and access without barriers, in the
    /// language of the country.
    pub access: Vec<String>,
}

/// When a practice is open on a day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Opening {
    pub day: Weekday,
    /// Like `08:00-12:00`.
    pub ranges: Vec<String>,
}

/// A kind of appointment that can be booked online.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct VisitReason {
    pub id: u64,
    pub name: String,
    /// The insurances it can be booked with: `public`, `private`. Empty if
    /// Doctolib does not say.
    pub insurances: Vec<String>,
    /// What it costs, mostly in Italy.
    pub price: Option<Price>,
    /// The calendars with its appointments.
    pub agenda_ids: Vec<u64>,
    /// The practices with these calendars.
    pub practice_ids: Vec<u64>,
    /// Calendars that patients with an insurance cannot book, although it is
    /// one of `insurances`, which other calendars accept.
    pub closed: Vec<Closed>,
    /// Calendars that new patients of the practice cannot book.
    pub closed_to_new: Vec<Closed>,
    /// Which ages it is for. Calendars without a limit take everybody.
    pub ages: Vec<AgeLimit>,
}

impl VisitReason {
    /// The calendars that a patient can book with an insurance, or with any.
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
                let new = new_patient && shut(&self.closed_to_new, *id, *own);
                !new && !refused(*id, *own) && !shut(&self.closed, *id, *own)
            })
        };
        self.agenda_ids.iter().copied().filter(open).collect()
    }
}

/// Calendars that some patients cannot book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Closed {
    /// `public` or `private`, if it is only for patients with this insurance.
    pub insurance: Option<String>,
    pub agenda_ids: Vec<u64>,
}

/// The free appointments of a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Slots {
    /// The name of the practitioner or the practice.
    pub name: String,
    pub visit_reason: ReasonName,
    /// The first day.
    #[schemars(with = "String")]
    pub from: Date,
    /// The number of days.
    pub days: u32,
    /// The free times on these days, in the local time of the practice.
    pub slots: Vec<String>,
    /// Who stands in for the practitioner at some of these times.
    pub substitutes: Vec<Substitute>,
    /// Times that can only be requested: the practice confirms or declines
    /// them later. Only the website can request them.
    pub requests: Vec<String>,
    /// The hours and weekdays that were asked for. Other times are left out.
    pub hours: Option<Hours>,
    /// The first free time after these days, if Doctolib names one.
    pub next_slot: Option<String>,
    /// Whether the practice has not opened these days for booking yet, which
    /// is not the same as fully booked.
    pub not_yet_open: bool,
    /// The page on Doctolib, where appointments are booked.
    pub url: String,
}

/// Somebody who stands in for the practitioner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Substitute {
    pub name: String,
    /// The times when they do.
    pub slots: Vec<String>,
}

/// A kind of appointment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ReasonName {
    pub id: u64,
    pub name: String,
}

/// The earliest free appointments with a speciality at a place.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Earliest {
    /// The speciality that was searched.
    pub speciality: Keyword,
    pub place: Place,
    /// How many practitioners were checked.
    pub checked: usize,
    /// How many there are: those with a free appointment within
    /// `within` days, or all if that is `null`.
    pub total: u64,
    pub within: Option<u32>,
    /// The gender that was asked for. Doctolib does not filter by it, so
    /// `total` counts everybody.
    pub gender: Option<Gender>,
    /// The radius in km that was asked for. `total` counts those outside too.
    pub radius: Option<u32>,
    /// The insurance the appointments can be booked with, if one was asked
    /// for.
    pub insurance: Option<Insurance>,
    /// Whether the appointments are only those that new patients can book.
    pub new_patient: bool,
    /// The age that was asked for, like `6 years`.
    pub age: Option<String>,
    /// The names of the kinds of appointments that were asked for. Empty if
    /// it is the kind that Doctolib picks for the search.
    pub reasons: Vec<String>,
    /// The hours and weekdays that were asked for. Appointments at other times
    /// do not count.
    pub hours: Option<Hours>,
    /// The last day on which appointments were looked for, if hours or weekdays
    /// were asked for. Somebody without a result can have a fitting one later.
    #[schemars(with = "Option<String>")]
    pub until: Option<Date>,
    /// How far away the farthest one is that was checked, if not everybody was.
    /// Somebody farther away can be missing for that reason alone.
    #[serde(skip)]
    pub reach: Option<f64>,
    /// How many of the checked are left out, since they have no such kind of
    /// appointment, or none for that insurance or for new patients.
    pub left_out: usize,
    /// How many were not checked, since the user blocked them.
    pub blocked: usize,
    /// Whether everybody who can have the earliest appointment was checked.
    /// If not, somebody else can have an earlier one.
    pub complete: bool,
    /// The earliest appointment of each practitioner that has one, the
    /// earliest first.
    pub appointments: Vec<Appointment>,
}

/// The earliest free appointment of a practitioner.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Appointment {
    /// In the local time of the practice.
    pub time: String,
    /// Who stands in for the practitioner then. `None` if nobody does, or if
    /// Doctolib does not say, like for later days.
    pub substitute: Option<String>,
    /// Whether it can only be requested on the website, and the practice
    /// confirms or declines it later.
    pub request: bool,
    pub practitioner: SearchResult,
}

/// The appointments of the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Appointments {
    /// Confirmed, the next ones.
    pub confirmed: Vec<OwnAppointment>,
    /// Requested, but not confirmed by the practice yet.
    pub pending: Vec<OwnAppointment>,
    /// In the past, the last ones first. Only there if asked for, and then the
    /// others are not.
    pub past: Vec<OwnAppointment>,
    /// Whether Doctolib has more to come than these.
    pub more: bool,
}

impl Appointments {
    /// Only those for the patient with this name, or this part of it, in whole
    /// words.
    pub fn only_for(mut self, name: &str) -> Result<Self, Error> {
        if name.trim().is_empty() {
            return Err(Error::InvalidInput("the name is empty".to_owned()));
        }
        let fits = |own: &OwnAppointment| called(own.patient.as_deref(), name);
        for list in [&mut self.confirmed, &mut self.pending, &mut self.past] {
            list.retain(fits);
        }
        Ok(self)
    }
}

/// Whether somebody has this name, or this part of it, in whole words.
pub(crate) fn called(person: Option<&str>, name: &str) -> bool {
    let person = person.unwrap_or_default().to_lowercase();
    let name = name.to_lowercase();
    name.split_whitespace()
        .all(|word| person.split_whitespace().any(|part| part == word))
}

/// Documents of the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Documents {
    pub documents: Vec<Document>,
}

/// A document of the account, without what is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Document {
    /// Its id, to save it.
    pub id: String,
    /// When it was shared or uploaded.
    pub created: String,
    /// What it is, as Doctolib names it, like `prescription`.
    pub kind: Option<String>,
    pub title: Option<String>,
    /// Who shared it.
    pub from: Option<String>,
    /// Whom it is for.
    pub patient: Option<String>,
    /// The type of the file, like `application/pdf`.
    pub content_type: Option<String>,
    /// Whether nobody has opened it yet.
    pub unread: bool,
    /// Whether the user uploaded it.
    pub uploaded: bool,
    /// Where the file is.
    #[serde(skip)]
    pub path: Option<String>,
}

/// An appointment of the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OwnAppointment {
    /// Its number, to cancel it.
    pub id: Option<String>,
    /// In the local time of the practice.
    pub start: String,
    pub end: Option<String>,
    /// The name of the practitioner or the practice.
    pub practitioner: String,
    pub speciality: Option<String>,
    /// Who stands in for the practitioner.
    pub substitute: Option<String>,
    /// The kind of appointment, if Doctolib says.
    pub visit_reason: Option<String>,
    /// Whom the appointment is for.
    pub patient: Option<String>,
    /// Where the practice is.
    pub address: Option<Address>,
    pub canceled: bool,
    /// Whether the practice still has to confirm it.
    pub pending: bool,
    /// The page of the practitioner on Doctolib.
    pub url: Option<String>,
}

/// The people in the account, for whom appointments can be booked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct People {
    pub people: Vec<Person>,
}

/// Somebody in the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Person {
    pub name: String,
    /// Whether this is the owner of the account.
    pub main: bool,
    pub insurance: Option<Insurance>,
    /// In years.
    pub age: Option<u32>,
}

/// An appointment that Doctolib holds for the user, before it is booked.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BookingPlan {
    /// In the local time of the practice.
    pub start: String,
    /// The name of the practitioner or the practice.
    pub name: String,
    pub address: Address,
    pub visit_reason: ReasonName,
    /// Whom the appointment is for.
    pub patient: String,
    /// The address of the patient, if the practice wants it.
    pub patient_address: Option<Address>,
    pub new_patient: bool,
    pub insurance: Option<Insurance>,
    pub price: Option<Price>,
    /// Who stands in for the practitioner.
    pub substitute: Option<String>,
    /// What the practice wants the patient to know.
    pub notices: Vec<String>,
    /// The page on Doctolib.
    pub url: String,
}

/// A successful sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SignedIn {
    pub signed_in: bool,
}

/// An error for machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ErrorBody {
    pub error: String,
    /// A stable name of the kind of error, like `blocked`.
    pub status: String,
    /// When requests are allowed again, if the error is about that.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub retry_after: Option<Timestamp>,
    /// What fits, if the error is about a choice.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}
