//! Saved searches, and what is new since their last check.
//!
//! `doctolib watch check` searches once. Whoever wants that regularly starts it
//! with cron, launchd or an agent.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::Context as _;
use doctolib_core::model::{Address, Earliest, ErrorBody, Slots};
use doctolib_core::{
    Client, Country, Error, MAX_DAYS, MAX_WITHIN, SearchQuery, SlotsQuery, Wanted, dirs,
};
use jiff::Timestamp;
use jiff::civil::Date;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::blocklist::Blocklist;
use crate::settings;

/// How many days ahead a profile is watched, unless there is a last day.
const DAYS: u32 = 60;

/// What to look for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum What {
    Search {
        query: SearchQuery,
        wanted: Wanted,
        check: usize,
        /// Whether the blocklist applies.
        block: bool,
    },
    Profile {
        query: SlotsQuery,
    },
}

/// A saved search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Watch {
    id: u32,
    /// What it is, for people.
    title: String,
    country: Country,
    what: What,
    /// The last day that matters.
    until: Option<Date>,
    checked: Option<Timestamp>,
    /// The first time of each profile at the last check, for a search.
    #[serde(default)]
    firsts: BTreeMap<String, First>,
    /// All times at the last check, for a profile.
    #[serde(default)]
    times: BTreeSet<String>,
    /// Those of them that could only be requested.
    #[serde(default)]
    requests: BTreeSet<String>,
    /// The day after the last one of that check.
    seen_until: Option<Date>,
}

/// The first time of somebody, and how far away they are in km.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct First {
    time: String,
    #[serde(default)]
    request: bool,
    distance: Option<f64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    /// The last number that was given. A check that still runs must not take a
    /// new search for a removed one.
    #[serde(default)]
    last: u32,
    watches: Vec<Watch>,
}

/// A saved search in a list.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Listed {
    pub(crate) id: u32,
    pub(crate) title: String,
    /// The last day that matters, if there is one.
    #[schemars(with = "Option<String>")]
    pub(crate) until: Option<Date>,
    /// When it was checked last.
    #[schemars(with = "Option<String>")]
    pub(crate) checked: Option<Timestamp>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Watches {
    pub(crate) watches: Vec<Listed>,
}

/// A free appointment that was not there at the last check.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct News {
    /// In the local time of the practice.
    pub(crate) time: String,
    /// The practitioner or the practice.
    pub(crate) name: String,
    /// The kind of appointment.
    pub(crate) visit_reason: Option<String>,
    /// Whether it can only be requested on the website, and the practice
    /// confirms or declines it later.
    pub(crate) request: bool,
    pub(crate) address: Option<Address>,
    /// In km from the place of the search.
    pub(crate) distance: Option<f64>,
    /// The page on Doctolib, where appointments are booked.
    pub(crate) url: Option<String>,
}

/// What a check of a saved search found.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Checked {
    pub(crate) id: u32,
    pub(crate) title: String,
    /// The appointments that are new since the last check, the earliest first.
    /// For a search, the first one of each practitioner, if it is new or
    /// earlier than before.
    pub(crate) new: Vec<News>,
    /// Whether its last day has passed. It can be removed.
    pub(crate) over: bool,
    /// Why it could not be checked.
    pub(crate) error: Option<ErrorBody>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Results {
    pub(crate) results: Vec<Checked>,
}

fn path() -> anyhow::Result<PathBuf> {
    let dir = dirs::state().context("the home directory is unknown")?;
    Ok(dir.join("watches.json"))
}

impl Stored {
    fn load() -> anyhow::Result<Self> {
        let path = path()?;
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| format!("cannot read {}", path.display()))?,
        };
        serde_json::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
    }

    fn store(&self) -> anyhow::Result<()> {
        settings::replace(&path()?, &serde_json::to_string_pretty(self)?)
    }
}

impl From<&Watch> for Listed {
    fn from(watch: &Watch) -> Self {
        Self {
            id: watch.id,
            title: watch.title.clone(),
            until: watch.until,
            checked: watch.checked,
        }
    }
}

/// The day of a time like `2027-01-21T13:30:00.000+01:00`.
fn day(time: &str) -> &str {
    time.get(..10).unwrap_or(time)
}

fn missing(id: u32) -> Error {
    Error::NotFound(format!(
        "there is no saved search {id}, see `doctolib watch`"
    ))
}

/// Saves a search. Looks for it once, so that a wrong name or address shows up
/// now.
pub(crate) async fn add(
    client: &Client,
    country: Country,
    mut what: What,
    until: Option<Date>,
) -> anyhow::Result<Listed> {
    let title = match &mut what {
        What::Search { query, wanted, .. } => {
            query.page = 1;
            let found = client.search(query).await?;
            let reasons = wanted.reasons.join(" or ");
            let parts = [&found.speciality.name, &query.place, &reasons];
            let parts = parts.into_iter().filter(|part| !part.is_empty());
            parts.cloned().collect::<Vec<_>>().join(", ")
        }
        What::Profile { query } => {
            (query.from, query.days) = (None, 1);
            let found = client.slots(query).await?;
            // The name can fit others later.
            query.reason = Some(found.visit_reason.id.to_string());
            format!("{}, {}", found.name, found.visit_reason.name)
        }
    };
    let mut stored = Stored::load()?;
    stored.last += 1;
    let watch = Watch {
        id: stored.last,
        title,
        country,
        what,
        until,
        checked: None,
        firsts: BTreeMap::new(),
        times: BTreeSet::new(),
        requests: BTreeSet::new(),
        seen_until: None,
    };
    let listed = Listed::from(&watch);
    stored.watches.push(watch);
    stored.store()?;
    Ok(listed)
}

pub(crate) fn list() -> anyhow::Result<Watches> {
    let watches = Stored::load()?.watches.iter().map(Listed::from).collect();
    Ok(Watches { watches })
}

pub(crate) fn remove(id: u32) -> anyhow::Result<Listed> {
    let mut stored = Stored::load()?;
    let mut ids = stored.watches.iter();
    let at = ids.position(|watch| watch.id == id);
    let watch = stored.watches.remove(at.ok_or_else(|| missing(id))?);
    stored.store()?;
    Ok(Listed::from(&watch))
}

/// Checks all saved searches, or one, and remembers what they found.
pub(crate) async fn check(client: &Client, only: Option<u32>) -> anyhow::Result<Results> {
    let mut watches = Stored::load()?.watches;
    watches.retain(|watch| only.is_none_or(|id| watch.id == id));
    if let (Some(id), true) = (only, watches.is_empty()) {
        return Err(missing(id).into());
    }
    let mut results = Vec::new();
    for mut watch in watches {
        let (new, over, error) = match watch.check(client).await {
            Ok(new) => (new.clone().unwrap_or_default(), new.is_none(), None),
            Err(error) => (Vec::new(), false, Some(error.body())),
        };
        if error.is_none() {
            // Others can have changed the list since.
            let mut stored = Stored::load()?;
            let same = stored.watches.iter_mut().filter(|old| old.id == watch.id);
            same.for_each(|old| old.clone_from(&watch));
            stored.store()?;
        }
        results.push(Checked {
            id: watch.id,
            title: watch.title,
            new,
            over,
            error,
        });
    }
    Ok(Results { results })
}

impl Watch {
    /// The days from today to the last one. `None` if that has passed.
    fn days(&self, today: Date, usual: u32) -> Option<u32> {
        let Some(until) = self.until else {
            return Some(usual);
        };
        let days = today.until(until).map_or(-1, |span| span.get_days()) + 1;
        u32::try_from(days).ok().filter(|days| *days > 0)
    }

    /// What is new. `None` if the last day has passed.
    async fn check(&mut self, client: &Client) -> Result<Option<Vec<News>>, Error> {
        let client = client.for_country(self.country)?;
        let Some(days) = self.days(client.today(), DAYS) else {
            return Ok(None);
        };
        let new = match self.what.clone() {
            What::Search {
                mut query,
                wanted,
                check,
                block,
            } => {
                // With a number of days, Doctolib names the nearest ones first,
                // which `earlier` relies on. Without, the soonest ones.
                let within = query.within.unwrap_or(MAX_WITHIN);
                query.within = Some(within.min(days));
                if block {
                    let list = Blocklist::load();
                    let list = list.map_err(|error| Error::InvalidInput(format!("{error:#}")))?;
                    query.blocked = list.slugs(self.country);
                }
                let found = client.earliest(&query, check, None, &wanted).await?;
                self.earlier(found)
            }
            What::Profile { mut query } => {
                query.days = days.min(MAX_DAYS);
                let found = client.slots(&query).await?;
                self.added(found)
            }
        };
        self.checked = Some(Timestamp::now());
        Ok(Some(new))
    }

    /// The practitioners with a first time that is new or earlier than before.
    fn earlier(&mut self, found: Earliest) -> Vec<News> {
        let last = self.until.map(|day| day.to_string());
        let fits = |time: &str| last.as_ref().is_none_or(|last| day(time) <= &**last);
        // Others took the place of those farther away than anybody who was
        // checked. Whoever is nearer and missing has nothing free any more.
        let mut firsts = std::mem::take(&mut self.firsts);
        let reach = found.reach.unwrap_or(f64::INFINITY);
        let before = firsts.clone();
        firsts.retain(|_, first| first.distance.is_some_and(|km| km > reach));
        let mut new = Vec::new();
        for found in found.appointments {
            let (time, who) = (found.time.clone(), found.practitioner);
            if !fits(&time) {
                continue;
            }
            let key = who.url.clone().unwrap_or_else(|| who.name.clone());
            let distance = who.distance;
            // One that could only be requested, and can be booked now, is new.
            let request = found.request;
            let better = |before: &First| time < before.time || (before.request && !request);
            if before.get(&key).is_none_or(better) {
                new.push(News {
                    time: time.clone(),
                    name: who.name,
                    visit_reason: who.visit_reason.map(|reason| reason.name),
                    request,
                    address: Some(who.address),
                    distance: who.distance,
                    url: who.url,
                });
            }
            firsts.insert(
                key,
                First {
                    time,
                    request,
                    distance,
                },
            );
        }
        self.firsts = firsts;
        new
    }

    /// The times that were not free before. Days that the last check did not
    /// reach are not new, only later.
    fn added(&mut self, found: Slots) -> Vec<News> {
        let reached = self.seen_until.map(|day| day.to_string());
        let known = |time: &str| reached.as_ref().is_some_and(|end| day(time) >= &**end);
        let requests: BTreeSet<String> = found.requests.into_iter().collect();
        let times: BTreeSet<String> = found.slots.into_iter().chain(requests.clone()).collect();
        let new = times.iter().filter(|time| {
            let better = self.requests.contains(*time) && !requests.contains(*time);
            (!self.times.contains(*time) || better) && !known(time)
        });
        let new = new.map(|time| News {
            time: time.clone(),
            name: found.name.clone(),
            visit_reason: Some(found.visit_reason.name.clone()),
            request: requests.contains(time),
            address: None,
            distance: None,
            url: Some(found.url.clone()),
        });
        let new = new.collect();
        self.times = times;
        self.requests = requests;
        let days = jiff::Span::new().days(found.days);
        self.seen_until = Some(found.from.saturating_add(days));
        new
    }
}

#[cfg(test)]
mod tests {
    use doctolib_core::model::{Appointment, Keyword, Place, ReasonName, SearchResult};
    use jiff::civil::date;

    use super::*;

    fn watch(until: Option<Date>) -> Watch {
        Watch {
            id: 1,
            title: "Zahnarzt, Musterstadt".to_owned(),
            country: Country::Germany,
            what: What::Profile {
                query: SlotsQuery::default(),
            },
            until,
            checked: None,
            firsts: BTreeMap::new(),
            times: BTreeSet::new(),
            requests: BTreeSet::new(),
            seen_until: None,
        }
    }

    fn time(day: u32) -> String {
        format!("2027-01-{day:02}T09:00:00.000+01:00")
    }

    fn days(new: &[News]) -> Vec<&str> {
        new.iter().map(|news| &news.time[8..10]).collect()
    }

    #[test]
    fn counts_the_days_that_are_left() {
        let today = date(2027, 1, 20);
        assert_eq!(watch(None).days(today, 60), Some(60));
        assert_eq!(watch(Some(date(2027, 1, 26))).days(today, 60), Some(7));
        assert_eq!(watch(Some(today)).days(today, 60), Some(1));
        assert_eq!(watch(Some(date(2027, 1, 19))).days(today, 60), None);
    }

    #[test]
    fn tells_which_times_of_a_profile_are_new() {
        let mut watch = watch(None);
        // From 100 on, they can only be requested.
        let mut find = |from: i8, free: &[u32]| {
            let (slots, requests): (Vec<u32>, Vec<u32>) = free.iter().partition(|day| **day < 100);
            let new = watch.added(Slots {
                name: "Praxis Muster".to_owned(),
                visit_reason: ReasonName {
                    id: 1,
                    name: "Kontrolle".to_owned(),
                },
                from: date(2027, 1, from),
                days: 10,
                slots: slots.into_iter().map(time).collect(),
                substitutes: Vec::new(),
                requests: requests.into_iter().map(|day| time(day - 100)).collect(),
                hours: None,
                next_slot: None,
                not_yet_open: false,
                url: "/x".to_owned(),
            });
            days(&new).join(" ")
        };
        assert_eq!(find(1, &[3, 5]), "03 05");
        assert_eq!(find(1, &[3, 5]), "");
        // One is gone, and one is free now.
        assert_eq!(find(1, &[4, 5]), "04");
        assert_eq!(find(1, &[3, 4, 5]), "03");
        // The last check did not reach the 11th.
        assert_eq!(find(2, &[3, 4, 5, 10, 11]), "10");
        // A request is news once, and again when it can be booked.
        assert_eq!(find(2, &[106]), "06");
        assert_eq!(find(2, &[106]), "");
        assert_eq!(find(2, &[6]), "06");
        assert_eq!(find(2, &[106]), "");
    }

    #[test]
    fn tells_which_practitioners_are_free_earlier() {
        let mut watch = watch(Some(date(2027, 1, 20)));
        let mut find = |reach: Option<f64>, free: &[(&str, f64, u32)]| {
            let appointments = free.iter().map(|(name, distance, day)| Appointment {
                // From 100 on, it can only be requested.
                time: time(*day % 100),
                substitute: None,
                request: *day >= 100,
                practitioner: somebody(name, *distance),
            });
            let new = watch.earlier(Earliest {
                speciality: Keyword {
                    slug: "zahnmedizin".to_owned(),
                    name: "Zahnarzt".to_owned(),
                },
                place: place(),
                checked: 2,
                total: 2,
                within: None,
                gender: None,
                radius: None,
                insurance: None,
                new_patient: false,
                age: None,
                reasons: Vec::new(),
                hours: None,
                until: None,
                reach,
                left_out: 0,
                blocked: 0,
                complete: true,
                appointments: appointments.collect(),
            });
            days(&new).join(" ")
        };
        // The last one is after the last day that matters.
        let (a, b) = (("a", 1.0, 10), ("b", 2.0, 12));
        assert_eq!(find(None, &[a, b, ("c", 3.0, 21)]), "10 12");
        // Later is no news, since only the first one was taken.
        assert_eq!(find(None, &[("a", 1.0, 11), b]), "");
        assert_eq!(find(None, &[a, b]), "10");
        assert_eq!(find(None, &[a]), "");
        assert_eq!(find(None, &[a, b]), "12");
        // Now only one is checked, so nobody knows about the other.
        assert_eq!(find(Some(1.0), &[a]), "");
        assert_eq!(find(None, &[a, b]), "");
        // The nearer one would have been checked, so nothing was free.
        assert_eq!(find(Some(2.0), &[b]), "");
        assert_eq!(find(Some(1.0), &[a]), "10");
        // A request at the same time as before is news when it can be booked.
        assert_eq!(find(None, &[("d", 1.0, 111)]), "11");
        assert_eq!(find(None, &[("d", 1.0, 111)]), "");
        assert_eq!(find(None, &[("d", 1.0, 11)]), "11");
    }

    fn place() -> Place {
        serde_json::from_value(serde_json::json!({
            "name": "Musterstadt", "town": "Musterstadt", "latitude": 50.1, "longitude": 8.1,
            "area": { "south": 50.0, "north": 50.2, "west": 8.0, "east": 8.2 },
        }))
        .unwrap()
    }

    fn somebody(name: &str, distance: f64) -> SearchResult {
        SearchResult {
            name: name.to_owned(),
            speciality: None,
            gender: None,
            address: Address::default(),
            distance: Some(distance),
            languages: Vec::new(),
            sector: None,
            telehealth: false,
            visit_reason: None,
            practice_id: None,
            url: None,
        }
    }
}
