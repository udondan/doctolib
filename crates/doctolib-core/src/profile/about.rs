//! Practice details from the public profile page.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::profile_slug;
use crate::language;
use crate::lookup::full_name;
use crate::model::{Opening, ProfileDetails};
use crate::{Client, Error, Weekday};

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    profile: Profile,
    #[serde(default)]
    details: Vec<Detail>,
    #[serde(default)]
    places: Vec<Place>,
}

#[derive(Deserialize)]
struct Profile {
    bio: Option<String>,
    website_url: Option<String>,
    languages: Option<Vec<Language>>,
}

#[derive(Deserialize)]
struct Language {
    iso_code: Option<String>,
}

/// Payment details of a practice.
#[derive(Deserialize)]
struct Detail {
    practice_id: Option<u64>,
    /// Payment methods and whether they're accepted.
    payment_means: Option<BTreeMap<String, Option<bool>>>,
}

#[derive(Deserialize)]
struct Place {
    #[serde(default)]
    practice_ids: Vec<u64>,
    opening_hours: Option<Vec<Hours>>,
    stations: Option<Vec<Station>>,
    access_informations: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Hours {
    /// Day of the week, where 0 is Sunday.
    day: usize,
    ranges: Vec<Vec<String>>,
    enabled: Option<bool>,
}

#[derive(Deserialize)]
struct Station {
    name: Option<String>,
    lines: Option<Vec<String>>,
}

impl Hours {
    fn opening(self) -> Option<Opening> {
        let day = *Weekday::ALL.get((self.day + 6) % 7)?;
        let ranges = self.ranges.iter().map(|range| range.join("-"));
        let ranges: Vec<String> = ranges.filter(|range| !range.is_empty()).collect();
        let open = self.enabled != Some(false) && !ranges.is_empty();
        open.then_some(Opening { day, ranges })
    }
}

impl Station {
    /// The stop with its lines, e.g. `U Musterplatz (U6, M1)`.
    fn text(self) -> Option<String> {
        let name = full_name(&[self.name]);
        let lines = self.lines.unwrap_or_default().join(", ");
        match (name.is_empty(), lines.is_empty()) {
            (true, _) => None,
            (_, true) => Some(name),
            _ => Some(format!("{name} ({lines})")),
        }
    }
}

/// Trims each line and drops empty ones.
fn text(text: Option<String>) -> Option<String> {
    let text = text?;
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let text = lines.collect::<Vec<_>>().join("\n");
    Some(text).filter(|text| !text.is_empty())
}

impl Client {
    /// Like [`Self::profile`], plus details from the public profile page. This
    /// takes an additional request. If that request fails, the rest is still
    /// returned.
    pub async fn profile_page(&self, url: &str) -> Result<ProfileDetails, Error> {
        let mut profile = self.profile(url).await?;
        let slug = profile_slug(&profile.url).unwrap_or_default();
        let path = format!("/profiles/{slug}.json");
        let part = (&*slug, "page");
        let page = self.cached::<Answer>(part, (&path, &[]), self.refresh);
        match page.await {
            Ok(Answer { data }) => data.add_to(&mut profile),
            Err(error) => profile.details_error = Some(error.to_string()),
        }
        Ok(profile)
    }
}

impl Data {
    fn add_to(self, to: &mut ProfileDetails) {
        to.description = text(self.profile.bio);
        to.website = text(self.profile.website_url);
        let languages = self.profile.languages.into_iter().flatten();
        let codes = languages.filter_map(|language| language.iso_code);
        to.languages = codes.map(language::from_doctolib).collect();
        for practice in &mut to.practices {
            let same = |ids: &[u64]| ids.iter().any(|id| practice.ids.contains(id));
            let details = self.details.iter();
            let details = details.filter(|detail| same(detail.practice_id.as_slice()));
            let means = details.filter_map(|detail| detail.payment_means.as_ref());
            let taken = means.flatten().filter(|(_, taken)| **taken == Some(true));
            practice.payment = taken.map(|(name, _)| name.clone()).collect();
        }
        for place in self.places {
            let same = |ids: &[u64]| ids.iter().any(|id| place.practice_ids.contains(id));
            let mut practices = to.practices.iter_mut();
            let Some(practice) = practices.find(|practice| same(&practice.ids)) else {
                continue;
            };
            let hours = place.opening_hours.into_iter().flatten();
            practice.opening_hours = hours.filter_map(Hours::opening).collect();
            practice
                .opening_hours
                .sort_by_key(|opening| opening.day as usize);
            let stations = place.stations.into_iter().flatten();
            practice.stations = stations.filter_map(Station::text).collect();
            practice.stations.dedup();
            let access = place.access_informations.into_iter().flatten();
            practice.access = access.filter_map(|line| text(Some(line))).collect();
        }
    }
}
