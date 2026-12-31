//! Searches for practitioners and practices.

use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::lookup::full_name;
use crate::model::{Address, Location, MatchedType, Price, Search, SearchResult, SpecialtyName};
use crate::profile::profile_slug;
use crate::{Client, Country, Error, language, tr};

const PATH: &str = "/patient-health-search/api/v1/hcp/search";

/// Sectors of the French health insurance system. Doctors belong to sector 1
/// or 2 or are not contracted (sector 3); others are either contracted or not.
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

/// Upper limit for [`SearchQuery::within`].
pub const MAX_WITHIN: u32 = 60;

/// Gender of a practitioner as listed on Doctolib.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Gender {
    Female,
    Male,
}

impl Gender {
    /// The people of this gender in the current language.
    pub fn label(self) -> String {
        match self {
            Self::Female => tr!(en: "female", de: "Frauen", fr: "femmes", it: "donne"),
            Self::Male => tr!(en: "male", de: "Männer", fr: "hommes", it: "uomini"),
        }
    }

    /// Doctolib's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Female => "female",
            Self::Male => "male",
        }
    }
}

/// Search criteria.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchQuery {
    /// Specialty by name or slug.
    #[serde(alias = "speciality")]
    pub specialty: String,
    /// Town, postal code or address.
    #[serde(alias = "place")]
    pub location: String,
    /// Only practitioners who speak one of these languages (ISO codes, e.g.
    /// `en`).
    pub languages: Vec<String>,
    /// Only practitioners who offer video consultations.
    pub telehealth: bool,
    /// Only practitioners in these French insurance sectors, see [`SECTORS`].
    pub sectors: Vec<String>,
    /// Only practitioners with availability in the next `within` days.
    pub within: Option<u32>,
    /// Only practitioners of this gender. Excludes practices and anyone whose
    /// gender isn't listed.
    pub gender: Option<Gender>,
    /// Only results within this distance in km, up to [`MAX_RADIUS`]. Excludes
    /// results without coordinates.
    pub radius: Option<u32>,
    /// Slugs of profiles to exclude, see [`crate::profile_slug`].
    #[serde(skip)]
    pub blocked: Vec<String>,
    /// Page number, starting at 1.
    pub page: u32,
}

/// Maximum search radius in km.
pub const MAX_RADIUS: u32 = 100;

/// How far results may be out of order by distance, in km.
const ROUGHLY: f64 = 5.0;

impl SearchQuery {
    /// Whether a result matches the requested gender and radius.
    pub(crate) fn fits(&self, result: &SearchResult) -> bool {
        let near = |radius: u32| result.distance.is_some_and(|km| km <= f64::from(radius));
        (self.gender.is_none() || result.gender == self.gender) && self.radius.is_none_or(near)
    }

    /// Whether this page is already so far out that later pages can't contain
    /// anyone nearby. Doctolib sorts by distance, but only roughly.
    pub(crate) fn beyond(&self, results: &[SearchResult]) -> bool {
        let far = |radius: u32| {
            let far = |km| km > f64::from(radius) + ROUGHLY;
            let mut distances = results.iter().map(|result| result.distance);
            distances.all(|distance| distance.is_some_and(far))
        };
        self.radius.is_some_and(far)
    }

    /// Whether the user has blocked this result.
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
    #[serde(rename = "speciality")]
    specialty: Option<Specialty>,
    location: Option<Site>,
    languages: Option<Vec<String>>,
    link: Option<String>,
    references: Option<References>,
    regulation_sector: Option<String>,
    matched_visit_motive: Option<Motive>,
    online_booking: Option<OnlineBooking>,
}

#[derive(Deserialize)]
struct Specialty {
    name: Option<String>,
}

#[derive(Deserialize)]
struct Site {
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
    fn result(self, client: &Client, location: &Location) -> SearchResult {
        let site = self.location.as_ref();
        let point = site.and_then(|site| Some((site.lat?, site.lng?)));
        let booking = self.online_booking.unwrap_or(OnlineBooking {
            agenda_ids: None,
            telehealth: None,
        });
        let address = self.location.map(|site| Address {
            street: site.address,
            zipcode: site.zipcode,
            city: site.city,
        });
        let gender = [Gender::Female, Gender::Male]
            .into_iter()
            .find(|gender| self.gender.as_deref() == Some(gender.name()));
        SearchResult {
            gender,
            name: full_name(&[self.title, self.first_name, self.name]),
            specialty: self.specialty.and_then(|specialty| specialty.name),
            address: address.unwrap_or_default(),
            distance: point.map(|(lat, lng)| location.distance(lat, lng)),
            languages: (self.languages.into_iter().flatten())
                .map(language::from_doctolib)
                .collect(),
            sector: self.regulation_sector,
            telehealth: booking.telehealth.unwrap_or(false),
            appointment_type: self
                .matched_visit_motive
                .and_then(|motive| motive.kind(booking.agenda_ids)),
            practice_id: self.references.and_then(|r| r.practice_id),
            url: self.link.and_then(|link| client.url(&link)),
        }
    }
}

impl Motive {
    /// The matching appointment type, using its own calendars or `agenda_ids`.
    fn kind(self, agenda_ids: Option<Vec<u64>>) -> Option<MatchedType> {
        Some(MatchedType {
            id: self.visit_motive_id?,
            name: full_name(&[self.name]),
            new_patients: self.allow_new_patients,
            price: self.fee.and_then(Fee::price),
            agenda_ids: self.agenda_ids.or(agenda_ids).unwrap_or_default(),
        })
    }
}

/// Whether `text` is the specialty's slug or one of its names, e.g. `Hautarzt`
/// for `Hautarzt / Dermatologe`.
fn names(keyword: &SpecialtyName, text: &str) -> bool {
    let text = text.to_lowercase();
    let name = keyword.name.to_lowercase();
    keyword.slug == text || name == text || name.split('/').any(|part| part.trim() == text)
}

/// Whether `text` looks like a slug, e.g. `zahnmedizin`.
fn like_slug(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn body(country: Country, slug: &str, location: &Location, query: &SearchQuery) -> Value {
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
    let area = query.radius.map_or(location.area, |km| location.around(km));
    json!({
        "keyword": slug,
        "location": { "place": {
            "name": location.town,
            "country": country.code(),
            "type": "locality",
            "viewport": {
                "northeast": { "lat": area.north, "lng": area.east },
                "southwest": { "lat": area.south, "lng": area.west },
            },
            "gpsPoint": { "lat": location.latitude, "lng": location.longitude },
        } },
        "filters": filters,
    })
}

/// Rejects a radius outside the supported range.
fn check_radius(radius: Option<u32>) -> Result<(), Error> {
    if radius.is_none_or(|km| (1..=MAX_RADIUS).contains(&km)) {
        return Ok(());
    }
    let message = tr!(
        en: "the radius must be between 1 and {MAX_RADIUS} km",
        de: "Der Umkreis muss zwischen 1 und {MAX_RADIUS} km liegen",
        fr: "le rayon doit être compris entre 1 et {MAX_RADIUS} km",
        it: "il raggio deve essere compreso tra 1 e {MAX_RADIUS} km",
    );
    Err(Error::InvalidInput(message))
}

/// Validates [`SearchQuery::within`].
pub(crate) fn check_within(within: Option<u32>) -> Result<(), Error> {
    if within.is_none_or(|days| (1..=MAX_WITHIN).contains(&days)) {
        return Ok(());
    }
    let message = tr!(
        en: "the number of days must be between 1 and {MAX_WITHIN}",
        de: "Die Anzahl der Tage muss zwischen 1 und {MAX_WITHIN} liegen",
        fr: "le nombre de jours doit être compris entre 1 et {MAX_WITHIN}",
        it: "il numero di giorni deve essere compreso tra 1 e {MAX_WITHIN}",
    );
    Err(Error::InvalidInput(message))
}

impl Client {
    /// Returns one page of practitioners and practices for a specialty at a
    /// location.
    pub async fn search(&self, query: &SearchQuery) -> Result<Search, Error> {
        let mut page = self.search_anyone(query).await?;
        page.results.retain(|result| query.fits(result));
        let all = page.results.len();
        page.results.retain(|result| !query.blocks(result));
        page.blocked = all - page.results.len();
        Ok(page)
    }

    /// Like [`Self::search`], but without filtering by gender.
    pub(crate) async fn search_anyone(&self, query: &SearchQuery) -> Result<Search, Error> {
        if query.page == 0 {
            return Err(Error::InvalidInput(tr!(
                en: "page numbers start at 1",
                de: "Die Seitenzahlen beginnen bei 1",
                fr: "la numérotation des pages commence à 1",
                it: "la numerazione delle pagine parte da 1",
            )));
        }
        self.check_sectors(&query.sectors)?;
        check_within(query.within)?;
        check_radius(query.radius)?;
        let text = query.specialty.trim();
        let keywords = self.lookup(text).await?.specialties;
        let exact = keywords.iter().find(|keyword| names(keyword, text));
        let location = self.location(&query.location).await?;
        // Doctolib only finds specialties by name, so try a slug as it is
        // before falling back to the best match.
        if exact.is_none() && like_slug(text) {
            let keyword = SpecialtyName {
                slug: text.to_owned(),
                name: text.to_owned(),
            };
            let found = self.search_keyword(&keyword, &location, query).await?;
            if found.total > 0 || self.is_slug(&keyword).await? {
                return Ok(found);
            }
        }
        let Some(keyword) = exact.or(keywords.first()) else {
            return Err(Error::NotFound(tr!(
                en: "no specialty found for {text:?}",
                de: "keine Fachrichtung zu {text:?}",
                fr: "aucune spécialité ne correspond à {text:?}",
                it: "nessuna specializzazione corrisponde a {text:?}",
            )));
        };
        self.search_keyword(keyword, &location, query).await
    }

    /// Doctolib silently ignores unknown sectors and any sector outside
    /// France.
    fn check_sectors(&self, sectors: &[String]) -> Result<(), Error> {
        if !sectors.is_empty() && self.country != Country::France {
            let message = tr!(
                en: "insurance sectors only exist in France",
                de: "Sektoren gibt es nur in Frankreich",
                fr: "les secteurs de convention n'existent qu'en France",
                it: "i settori convenzionati esistono solo in Francia",
            );
            return Err(Error::InvalidInput(message));
        }
        let known = |sector: &&String| SECTORS.contains(&sector.as_str());
        match sectors.iter().find(|sector| !known(sector)) {
            None => Ok(()),
            Some(sector) => {
                let all = SECTORS.join(", ");
                Err(Error::InvalidInput(tr!(
                    en: "unknown sector {sector:?}, choose from: {all}",
                    de: "Unbekannter Sektor {sector:?}. Möglich sind: {all}",
                    fr: "secteur {sector:?} inconnu, valeurs possibles : {all}",
                    it: "settore {sector:?} sconosciuto, valori possibili: {all}",
                )))
            }
        }
    }

    /// Checks whether a specialty exists by searching the entire country.
    /// Doctolib responds the same way to an unknown slug and to a search
    /// without results.
    async fn is_slug(&self, keyword: &SpecialtyName) -> Result<bool, Error> {
        let anyone = SearchQuery {
            page: 1,
            ..SearchQuery::default()
        };
        let country = self.country.location();
        let found = self.search_keyword(keyword, &country, &anyone).await?;
        Ok(found.total > 0)
    }

    pub(crate) async fn search_keyword(
        &self,
        keyword: &SpecialtyName,
        location: &Location,
        query: &SearchQuery,
    ) -> Result<Search, Error> {
        // Doctolib starts counting at 0.
        let page = [("page", (query.page - 1).to_string())];
        let body = body(self.country, &keyword.slug, location, query);
        let answer: Answer = self.doctolib.post(PATH, &page, &body).await?;
        let results = answer.healthcare_providers.into_iter();
        Ok(Search {
            specialty: keyword.clone(),
            location: location.clone(),
            total: answer.total,
            page: query.page,
            gender: query.gender,
            radius: query.radius,
            blocked: 0,
            results: results
                .map(|provider| provider.result(self, location))
                .collect(),
        })
    }
}
