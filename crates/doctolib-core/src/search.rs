//! Searches practitioners and practices at a place.

use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::keywords::full_name;
use crate::model::{Address, Keyword, MatchedReason, Place, Price, Search, SearchResult};
use crate::profile::profile_slug;
use crate::{Client, Country, Error, language};

const PATH: &str = "/patient-health-search/api/v1/hcp/search";

/// The sectors of the French health insurance: doctors are in 1, 2 or not
/// contracted (3), others are contracted or not.
pub const SECTORS: [&str; 12] = [
    "contracted_1",
    "contracted_1_with_extra",
    "contracted_1_with_optam",
    "contracted_1_with_optam_co",
    "contracted_2",
    "contracted_2_with_optam",
    "contracted_2_with_optam_co",
    "non_contracted",
    "contracted",
    "contracted_with_extra",
    "organization_contracted",
    "organization_non_contracted",
];

/// The most days [`SearchQuery::within`] can have.
pub const MAX_WITHIN: u32 = 60;

/// The gender of a practitioner, as Doctolib names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Gender {
    Female,
    Male,
}

impl Gender {
    /// The name on Doctolib.
    pub fn name(self) -> &'static str {
        match self {
            Self::Female => "female",
            Self::Male => "male",
        }
    }
}

/// What to search.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchQuery {
    /// A speciality, by its name or its slug.
    pub speciality: String,
    /// A town, a postal code or an address.
    pub place: String,
    /// Only practitioners who speak one of these languages, codes like `en`.
    pub languages: Vec<String>,
    /// Only practitioners with video consultations.
    pub telehealth: bool,
    /// Only practitioners in these sectors of the French health insurance,
    /// some of [`SECTORS`].
    pub sectors: Vec<String>,
    /// Only practitioners with a free appointment within this many days.
    pub within: Option<u32>,
    /// Only practitioners of this gender. Leaves out practices, and whom
    /// Doctolib names no gender for.
    pub gender: Option<Gender>,
    /// Only within this many km of the place, as the crow flies, up to
    /// [`MAX_RADIUS`]. Leaves out whom Doctolib names no location for.
    pub radius: Option<u32>,
    /// Leaves out these profiles, by [`crate::profile_slug`].
    #[serde(skip)]
    pub blocked: Vec<String>,
    /// The page, from 1.
    pub page: u32,
}

/// The largest radius of a search in km.
pub const MAX_RADIUS: u32 = 100;

/// How far the order of the results can be from that of their distances, in
/// km.
const ROUGHLY: f64 = 5.0;

impl SearchQuery {
    /// Whether a result has the gender and the distance that are asked for.
    pub(crate) fn fits(&self, result: &SearchResult) -> bool {
        let near = |radius: u32| result.distance.is_some_and(|km| km <= f64::from(radius));
        (self.gender.is_none() || result.gender == self.gender) && self.radius.is_none_or(near)
    }

    /// Whether everybody on a page is so far away that nobody on a later one
    /// is near. Doctolib puts the nearest first, but only roughly.
    pub(crate) fn beyond(&self, results: &[SearchResult]) -> bool {
        let far = |radius: u32| {
            let far = |km| km > f64::from(radius) + ROUGHLY;
            let mut distances = results.iter().map(|result| result.distance);
            distances.all(|distance| distance.is_some_and(far))
        };
        self.radius.is_some_and(far)
    }

    /// Whether the user does not want to see a result.
    pub(crate) fn blocks(&self, result: &SearchResult) -> bool {
        let slug = result.url.as_deref().and_then(profile_slug);
        slug.is_some_and(|slug| self.blocked.contains(&slug))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    total: u64,
    healthcare_providers: Vec<Provider>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Provider {
    title: Option<String>,
    first_name: Option<String>,
    name: Option<String>,
    gender: Option<String>,
    speciality: Option<Speciality>,
    location: Option<Location>,
    languages: Option<Vec<String>>,
    link: Option<String>,
    references: Option<References>,
    regulation_sector: Option<String>,
    matched_visit_motive: Option<Motive>,
    online_booking: Option<OnlineBooking>,
}

#[derive(Deserialize)]
struct Speciality {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Location {
    lat: Option<f64>,
    lng: Option<f64>,
    address: Option<String>,
    zipcode: Option<String>,
    city: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct References {
    practice_id: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Motive {
    visit_motive_id: Option<u64>,
    name: Option<String>,
    allow_new_patients: Option<bool>,
    fee: Option<Fee>,
    agenda_ids: Option<Vec<u64>>,
}

#[derive(Deserialize)]
struct Fee {
    amount: Option<f64>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

impl Fee {
    fn price(self) -> Option<Price> {
        let from = self.amount?;
        let fixed = self.kind.as_deref() == Some("UNIQUE");
        Some(Price {
            from,
            to: fixed.then_some(from),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnlineBooking {
    agenda_ids: Option<Vec<u64>>,
    telehealth: Option<bool>,
}

impl Provider {
    fn result(self, client: &Client, place: &Place) -> SearchResult {
        let location = self.location.as_ref();
        let point = location.and_then(|location| Some((location.lat?, location.lng?)));
        let booking = self.online_booking.unwrap_or(OnlineBooking {
            agenda_ids: None,
            telehealth: None,
        });
        let address = self.location.map(|location| Address {
            street: location.address,
            zipcode: location.zipcode,
            city: location.city,
        });
        let gender = [Gender::Female, Gender::Male]
            .into_iter()
            .find(|gender| self.gender.as_deref() == Some(gender.name()));
        SearchResult {
            gender,
            name: full_name(&[self.title, self.first_name, self.name]),
            speciality: self.speciality.and_then(|speciality| speciality.name),
            address: address.unwrap_or_default(),
            distance: point.map(|(lat, lng)| place.distance(lat, lng)),
            languages: (self.languages.into_iter().flatten())
                .map(language::from_doctolib)
                .collect(),
            sector: self.regulation_sector,
            telehealth: booking.telehealth.unwrap_or(false),
            visit_reason: self
                .matched_visit_motive
                .and_then(|motive| motive.reason(booking.agenda_ids)),
            practice_id: self.references.and_then(|r| r.practice_id),
            url: self.link.and_then(|link| client.url(&link)),
        }
    }
}

impl Motive {
    /// The kind of appointment, in its own calendars or else in `agenda_ids`.
    fn reason(self, agenda_ids: Option<Vec<u64>>) -> Option<MatchedReason> {
        Some(MatchedReason {
            id: self.visit_motive_id?,
            name: full_name(&[self.name]),
            new_patients: self.allow_new_patients,
            price: self.fee.and_then(Fee::price),
            agenda_ids: self.agenda_ids.or(agenda_ids).unwrap_or_default(),
        })
    }
}

/// Whether `text` is the slug of the speciality or one of its names, like
/// `Hautarzt` of `Hautarzt / Dermatologe`.
fn names(keyword: &Keyword, text: &str) -> bool {
    let text = text.to_lowercase();
    let name = keyword.name.to_lowercase();
    keyword.slug == text || name == text || name.split('/').any(|part| part.trim() == text)
}

/// Whether `text` could be a slug, like `zahnmedizin`.
fn like_slug(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn body(country: Country, slug: &str, place: &Place, query: &SearchQuery) -> Value {
    let mut filters = json!({});
    if !query.languages.is_empty() {
        let codes = query.languages.iter();
        let codes: Vec<String> = codes.map(|code| language::to_doctolib(code)).collect();
        filters["languages"] = json!(codes);
    }
    if query.telehealth {
        filters["telehealth"] = json!(true);
    }
    if let Some(days) = query.within {
        let end = Timestamp::now() + Duration::from_hours(24 * u64::from(days));
        filters["availabilitiesBefore"] = json!(format!("{end:.3}"));
    }
    if !query.sectors.is_empty() {
        let sectors = query.sectors.iter().map(|sector| sector.to_uppercase());
        filters["regulationSector"] = json!(sectors.collect::<Vec<_>>());
    }
    let area = query.radius.map_or(place.area, |km| place.around(km));
    json!({
        "keyword": slug,
        "location": { "place": {
            "name": place.town,
            "country": country.code(),
            "type": "locality",
            "viewport": {
                "northeast": { "lat": area.north, "lng": area.east },
                "southwest": { "lat": area.south, "lng": area.west },
            },
            "gpsPoint": { "lat": place.latitude, "lng": place.longitude },
        } },
        "filters": filters,
    })
}

/// Refuses a radius out of range.
fn check_radius(radius: Option<u32>) -> Result<(), Error> {
    if radius.is_none_or(|km| (1..=MAX_RADIUS).contains(&km)) {
        return Ok(());
    }
    let message = format!("the radius must be 1 to {MAX_RADIUS} km");
    Err(Error::InvalidInput(message))
}

/// Checks [`SearchQuery::within`].
pub(crate) fn check_within(within: Option<u32>) -> Result<(), Error> {
    if within.is_none_or(|days| (1..=MAX_WITHIN).contains(&days)) {
        return Ok(());
    }
    let message = format!("the days to search must be 1 to {MAX_WITHIN}");
    Err(Error::InvalidInput(message))
}

impl Client {
    /// One page of the practitioners and practices with a speciality at a
    /// place.
    pub async fn search(&self, query: &SearchQuery) -> Result<Search, Error> {
        let mut page = self.search_everybody(query).await?;
        page.results.retain(|result| query.fits(result));
        let all = page.results.len();
        page.results.retain(|result| !query.blocks(result));
        page.blocked = all - page.results.len();
        Ok(page)
    }

    /// Like [`Self::search`], but with every gender.
    pub(crate) async fn search_everybody(&self, query: &SearchQuery) -> Result<Search, Error> {
        if query.page == 0 {
            return Err(Error::InvalidInput("the first page is 1".to_owned()));
        }
        self.check_sectors(&query.sectors)?;
        check_within(query.within)?;
        check_radius(query.radius)?;
        let text = query.speciality.trim();
        let keywords = self.keywords(text).await?.keywords;
        let exact = keywords.iter().find(|keyword| names(keyword, text));
        let place = self.place(&query.place).await?;
        // Doctolib finds specialities by name only, so a slug is tried as it
        // is before the best guess.
        if exact.is_none() && like_slug(text) {
            let keyword = Keyword {
                slug: text.to_owned(),
                name: text.to_owned(),
            };
            let found = self.search_keyword(&keyword, &place, query).await?;
            if found.total > 0 || self.is_slug(&keyword).await? {
                return Ok(found);
            }
        }
        let Some(keyword) = exact.or(keywords.first()) else {
            return Err(Error::NotFound(format!("no speciality fits {text:?}")));
        };
        self.search_keyword(keyword, &place, query).await
    }

    /// Doctolib ignores sectors it does not know, and those outside France.
    fn check_sectors(&self, sectors: &[String]) -> Result<(), Error> {
        if !sectors.is_empty() && self.country != Country::France {
            let message = "only France has sectors of the health insurance";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let known = |sector: &&String| SECTORS.contains(&sector.as_str());
        match sectors.iter().find(|sector| !known(sector)) {
            None => Ok(()),
            Some(sector) => Err(Error::InvalidInput(format!(
                "there is no sector {sector:?}, there are: {}",
                SECTORS.join(", ")
            ))),
        }
    }

    /// Whether there is anybody with `keyword` in the country. Doctolib
    /// answers alike to an unknown slug and to a search without results.
    async fn is_slug(&self, keyword: &Keyword) -> Result<bool, Error> {
        let everybody = SearchQuery {
            page: 1,
            ..SearchQuery::default()
        };
        let country = self.country.place();
        let found = self.search_keyword(keyword, &country, &everybody).await?;
        Ok(found.total > 0)
    }

    pub(crate) async fn search_keyword(
        &self,
        keyword: &Keyword,
        place: &Place,
        query: &SearchQuery,
    ) -> Result<Search, Error> {
        // Doctolib counts from 0.
        let page = [("page", (query.page - 1).to_string())];
        let body = body(self.country, &keyword.slug, place, query);
        let answer: Answer = self.doctolib.post(PATH, &page, &body).await?;
        let results = answer.healthcare_providers.into_iter();
        Ok(Search {
            speciality: keyword.clone(),
            place: place.clone(),
            total: answer.total,
            page: query.page,
            gender: query.gender,
            radius: query.radius,
            blocked: 0,
            results: results
                .map(|provider| provider.result(self, place))
                .collect(),
        })
    }
}
