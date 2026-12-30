//! The practices and the kinds of appointments of a profile.

use serde::Deserialize;

use crate::keywords::full_name;
use crate::model::{Address, ClosedToNew, Practice, Price, ProfileDetails, VisitReason};
use crate::{Client, Error};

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
    name_with_title: Option<String>,
    speciality: Option<Speciality>,
}

#[derive(Deserialize)]
struct Speciality {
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
}

/// Calendars that take no new patients. Without numbers, it is all.
#[derive(Deserialize)]
struct Restriction {
    insurance_sector: Option<String>,
    agenda_ids: Option<Vec<u64>>,
}

#[derive(Deserialize)]
struct Configuration {
    insurance: Option<String>,
    disabled: Option<bool>,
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

/// The range of several prices, which can differ between calendars.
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
        }
    }
}

impl Motive {
    /// `None` if no calendar has such appointments, or if they are disabled
    /// for every insurance.
    fn reason(self, agendas: &[Agenda], fees: &[Fee]) -> Option<VisitReason> {
        let agendas = agendas
            .iter()
            .filter(|agenda| agenda.visit_motive_ids.contains(&self.id));
        let (agenda_ids, mut practice_ids): (Vec<_>, Vec<_>) = agendas
            .map(|agenda| (agenda.id, agenda.practice_id))
            .unzip();
        practice_ids.sort_unstable();
        practice_ids.dedup();
        let mut configurations = self.configurations.unwrap_or_default();
        let specified = !configurations.is_empty();
        configurations.retain(|configuration| configuration.disabled != Some(true));
        let bookable = !agenda_ids.is_empty() && (configurations.is_empty() != specified);
        let ids: Vec<u64> = configurations.iter().filter_map(|c| c.fee_id).collect();
        let fees = fees.iter().filter(|fee| ids.contains(&fee.id));
        let price = range(fees.filter_map(Fee::price));
        let mut insurances: Vec<String> = configurations
            .into_iter()
            .filter_map(|configuration| configuration.insurance)
            .collect();
        insurances.sort_unstable();
        insurances.dedup();
        let closed = self.new_patient_restrictions.into_iter();
        let closed = closed.map(|closed| {
            let ids = closed.agenda_ids.filter(|ids| !ids.is_empty());
            ClosedToNew {
                insurance: closed.insurance_sector,
                agenda_ids: ids.unwrap_or_else(|| agenda_ids.clone()),
            }
        });
        let closed_to_new = closed.collect();
        bookable.then(|| VisitReason {
            closed_to_new,
            id: self.id,
            name: full_name(&[self.name]),
            insurances,
            price,
            agenda_ids,
            practice_ids,
        })
    }
}

impl Client {
    /// The profile with the address `url`, or a path on Doctolib.
    pub async fn profile(&self, url: &str) -> Result<ProfileDetails, Error> {
        let page = self.doctolib.page(url.trim());
        let slug = page.as_ref().and_then(|page| {
            let last = page.path_segments()?.rfind(|part| !part.is_empty())?;
            Some(last.to_owned())
        });
        let (Some(page), Some(slug)) = (page, slug) else {
            let message = format!("{url:?} is not the address of a profile on Doctolib");
            return Err(Error::InvalidInput(message));
        };
        let query = [
            ("profile_slug", slug),
            ("locale", self.country.code().to_owned()),
        ];
        let Answer { data } = self.doctolib.get(PATH, &query).await?;
        let reasons = data.visit_motives.into_iter();
        Ok(ProfileDetails {
            name: full_name(&[data.profile.name_with_title]),
            speciality: data.profile.speciality.and_then(|s| s.name),
            url: page.into(),
            practices: data.places.into_iter().map(Place::practice).collect(),
            visit_reasons: reasons
                .filter_map(|motive| motive.reason(&data.agendas, &data.fees))
                .collect(),
        })
    }
}
