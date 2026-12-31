//! A profile's practices and appointment types.

mod about;

use serde::Deserialize;

use crate::age::{AgeLimit, Refused};
use crate::lookup::full_name;
use crate::model::{Address, AppointmentType, Closed, Practice, Price, ProfileDetails};
use crate::{Client, Error, tr};

const PATH: &str = "/online_booking/api/slot_selection_funnel/v1/info.json";

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    profile: Profile,
    places: Vec<Place>,
    visit_motives: Vec<Motive>,
    agendas: Vec<Agenda>,
    #[serde(default)]
    fees: Vec<Fee>,
}

#[derive(Deserialize)]
struct Profile {
    id: Option<u64>,
    name_with_title: Option<String>,
    #[serde(rename = "speciality")]
    specialty: Option<Specialty>,
    bookable_on_request_enabled: Option<bool>,
}

#[derive(Deserialize)]
struct Specialty {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Place {
    name: Option<String>,
    address: Option<String>,
    zipcode: Option<String>,
    city: Option<String>,
    landline_number: Option<String>,
    practice_ids: Vec<u64>,
}

#[derive(Deserialize)]
struct Motive {
    id: u64,
    name: Option<String>,
    configurations: Option<Vec<Configuration>>,
    #[serde(default)]
    new_patient_restrictions: Vec<Restriction>,
    age_referral_restrictions: Option<Vec<AgeRestriction>>,
}

/// Calendars that don't accept certain ages.
#[derive(Deserialize)]
struct AgeRestriction {
    #[serde(flatten)]
    calendars: Restriction,
    age: Option<Refused>,
}

/// Calendars that don't accept new patients. No IDs means all of them.
#[derive(Deserialize)]
struct Restriction {
    insurance_sector: Option<String>,
    agenda_ids: Option<Vec<u64>>,
}

/// Who can book an appointment type, either in all calendars or in the one
/// specified. Rules for a single calendar take precedence.
#[derive(Deserialize)]
struct Configuration {
    insurance: Option<String>,
    agenda_id: Option<u64>,
    disabled: Option<bool>,
    online_booking_status: Option<String>,
    fee_id: Option<u64>,
}

#[derive(Deserialize)]
struct Fee {
    id: u64,
    min_price: Option<String>,
    max_price: Option<String>,
    is_fixed: Option<bool>,
}

impl Fee {
    fn price(&self) -> Option<Price> {
        let from: f64 = self.min_price.as_ref()?.parse().ok()?;
        let to = self.max_price.as_ref().and_then(|price| price.parse().ok());
        let fixed = self.is_fixed.unwrap_or(false).then_some(from);
        Some(Price {
            from,
            to: to.or(fixed),
        })
    }
}

impl Configuration {
    /// Whether patients can book online, or `None` if not specified.
    fn open(&self) -> Option<bool> {
        match (self.disabled, self.online_booking_status.as_deref()) {
            (Some(true), _) | (_, Some("disabled")) => Some(false),
            (None, None) => None,
            _ => Some(true),
        }
    }
}

/// Whether patients with this insurance can book a calendar.
fn open(configurations: &[Configuration], insurance: Option<&str>, agenda: u64) -> bool {
    let rule = |id: Option<u64>| {
        let mut rules = configurations.iter();
        let rule =
            rules.find(|rule| rule.insurance.as_deref() == insurance && rule.agenda_id == id);
        rule.and_then(Configuration::open)
    };
    rule(Some(agenda)).or_else(|| rule(None)).unwrap_or(true)
}

/// Combines the prices of several calendars into a range.
fn range(prices: impl Iterator<Item = Price>) -> Option<Price> {
    prices.reduce(|a, b| Price {
        from: a.from.min(b.from),
        to: a.to.zip(b.to).map(|(a, b)| a.max(b)),
    })
}

#[derive(Deserialize)]
struct Agenda {
    id: u64,
    practice_id: u64,
    visit_motive_ids: Vec<u64>,
}

impl Place {
    fn practice(self) -> Practice {
        Practice {
            ids: self.practice_ids,
            name: self.name.filter(|name| !name.is_empty()),
            address: Address {
                street: self.address,
                zipcode: self.zipcode,
                city: self.city,
            },
            phone: self.landline_number,
            payment: Vec::new(),
            opening_hours: Vec::new(),
            stations: Vec::new(),
            access: Vec::new(),
        }
    }
}

impl Motive {
    /// Returns `None` if no calendar offers this type or it's disabled for
    /// every insurance.
    fn kind(self, agendas: &[Agenda], fees: &[Fee]) -> Option<AppointmentType> {
        let agendas = agendas
            .iter()
            .filter(|agenda| agenda.visit_motive_ids.contains(&self.id));
        let (agenda_ids, mut practice_ids): (Vec<_>, Vec<_>) = agendas
            .map(|agenda| (agenda.id, agenda.practice_id))
            .unzip();
        practice_ids.sort_unstable();
        practice_ids.dedup();
        let configurations = self.configurations.unwrap_or_default();
        let rules = configurations
            .iter()
            .filter(|rule| rule.open() != Some(false));
        let ids: Vec<u64> = rules.filter_map(|rule| rule.fee_id).collect();
        let fees = fees.iter().filter(|fee| ids.contains(&fee.id));
        let price = range(fees.filter_map(Fee::price));

        let mut names: Vec<_> = configurations
            .iter()
            .map(|rule| rule.insurance.as_deref())
            .collect();
        names.sort_unstable();
        names.dedup();
        let mut bookable = !agenda_ids.is_empty() && names.is_empty();
        let (mut insurances, mut closed) = (Vec::new(), Vec::new());
        for insurance in names {
            let shut = |id: &u64| !open(&configurations, insurance, *id);
            let shut: Vec<u64> = agenda_ids.iter().copied().filter(shut).collect();
            if shut.len() == agenda_ids.len() {
                continue;
            }
            bookable = true;
            insurances.extend(insurance.map(str::to_owned));
            if !shut.is_empty() {
                closed.push(Closed {
                    insurance: insurance.map(str::to_owned),
                    agenda_ids: shut,
                });
            }
        }
        let calendars = |restriction: Restriction| {
            let ids = restriction.agenda_ids.filter(|ids| !ids.is_empty());
            Closed {
                insurance: restriction.insurance_sector.filter(|name| name != "all"),
                agenda_ids: ids.unwrap_or_else(|| agenda_ids.clone()),
            }
        };
        let restrictions = self.new_patient_restrictions.into_iter();
        let closed_to_new_patients = restrictions.map(calendars).collect();
        let limits = self.age_referral_restrictions.into_iter().flatten();
        let ages = limits.filter_map(|limit| {
            let of = calendars(limit.calendars);
            AgeLimit::read(of.insurance, of.agenda_ids, &limit.age?)
        });
        let ages = ages.collect();
        bookable.then(|| AppointmentType {
            closed,
            closed_to_new_patients,
            ages,
            id: self.id,
            name: full_name(&[self.name]),
            insurances,
            price,
            agenda_ids,
            practice_ids,
        })
    }
}

/// Extracts the slug that identifies a profile, i.e. the last segment of the
/// URL path.
pub fn profile_slug(url: &str) -> Option<String> {
    let path = url.trim().split(['?', '#']).next()?;
    let slug = path.rsplit('/').find(|part| !part.is_empty())?;
    Some(slug.to_lowercase())
}

impl Client {
    /// Loads the profile at `url`, which may also be a path on Doctolib. It may
    /// come from the cache and be up to a day old.
    pub async fn profile(&self, url: &str) -> Result<ProfileDetails, Error> {
        self.load_profile(url, self.refresh).await
    }

    /// Loads a profile, bypassing the cache if `refresh` is set.
    pub(crate) async fn load_profile(
        &self,
        url: &str,
        refresh: bool,
    ) -> Result<ProfileDetails, Error> {
        let page = self.doctolib.page(url.trim());
        let slug = page.as_ref().and_then(|page| {
            let last = page.path_segments()?.rfind(|part| !part.is_empty())?;
            Some(last.to_owned())
        });
        let (Some(page), Some(slug)) = (page, slug) else {
            let message = tr!(
                en: "{url:?} is not a Doctolib profile URL",
                de: "{url:?} ist keine Profil-URL von Doctolib",
                fr: "{url:?} n'est pas l'URL d'un profil Doctolib",
                it: "{url:?} non è l'URL di un profilo Doctolib",
            );
            return Err(Error::InvalidInput(message));
        };
        let query = [
            ("profile_slug", slug.clone()),
            ("locale", self.country.code().to_owned()),
        ];
        let part = (&*slug, "info");
        let Answer { data } = self.cached(part, (PATH, &query), refresh).await?;
        let kinds = data.visit_motives.into_iter();
        Ok(ProfileDetails {
            id: data.profile.id,
            name: full_name(&[data.profile.name_with_title]),
            specialty: data.profile.specialty.and_then(|s| s.name),
            on_request: data.profile.bookable_on_request_enabled != Some(false),
            url: page.into(),
            languages: Vec::new(),
            website: None,
            description: None,
            details_error: None,
            practices: data.places.into_iter().map(Place::practice).collect(),
            appointment_types: kinds
                .filter_map(|motive| motive.kind(&data.agendas, &data.fees))
                .collect(),
        })
    }
}
