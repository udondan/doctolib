//! The practices and the kinds of appointments of a profile.

use serde::Deserialize;

use crate::keywords::full_name;
use crate::model::{Address, Practice, ProfileDetails, VisitReason};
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
}

#[derive(Deserialize)]
struct Configuration {
    insurance: Option<String>,
    disabled: Option<bool>,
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
    fn reason(self, agendas: &[Agenda]) -> Option<VisitReason> {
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
        let mut insurances: Vec<String> = configurations
            .into_iter()
            .filter_map(|configuration| configuration.insurance)
            .collect();
        insurances.sort_unstable();
        insurances.dedup();
        bookable.then(|| VisitReason {
            id: self.id,
            name: full_name(&[self.name]),
            insurances,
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
            ("locale", self.country.locale().to_owned()),
        ];
        let Answer { data } = self.doctolib.get(PATH, &query).await?;
        let reasons = data.visit_motives.into_iter();
        Ok(ProfileDetails {
            name: full_name(&[data.profile.name_with_title]),
            speciality: data.profile.speciality.and_then(|s| s.name),
            url: page.into(),
            practices: data.places.into_iter().map(Place::practice).collect(),
            visit_reasons: reasons
                .filter_map(|motive| motive.reason(&data.agendas))
                .collect(),
        })
    }
}
