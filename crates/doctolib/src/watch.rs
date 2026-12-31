//! Saved searches and what's new since the last check.
//!
//! `doctolib watch check` runs them once. To check regularly, schedule it with
//! cron, launchd or an agent.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::Context as _;
use doctolib_core::model::{Address, Earliest, ErrorBody, Slots};
use doctolib_core::{
    Client, Country, Error, MAX_DAYS, MAX_WITHIN, SearchQuery, SlotsQuery, Wanted, dirs, tr,
};
use jiff::Timestamp;
use jiff::civil::Date;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::blocklist::Blocklist;
use crate::{settings, text};

/// Number of days to watch a profile unless an end date is set.
const DAYS: u32 = 60;

/// What to look for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum What {
    Search {
        query: SearchQuery,
        wanted: Wanted,
        #[serde(alias = "check")]
        limit: usize,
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
    /// Human-readable title.
    title: String,
    country: Country,
    what: What,
    /// Last day to consider.
    until: Option<Date>,
    checked: Option<Timestamp>,
    /// For a search: each profile's first slot at the last check.
    #[serde(default)]
    firsts: BTreeMap<String, First>,
    /// For a profile: all slots at the last check.
    #[serde(default)]
    times: BTreeSet<String>,
    /// Those among them that could only be requested.
    #[serde(default)]
    requests: BTreeSet<String>,
    /// The day after the last one covered by that check.
    seen_until: Option<Date>,
}

/// A practitioner's first slot and their distance in km.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct First {
    time: String,
    #[serde(default)]
    #[serde(alias = "request")]
    on_request: bool,
    distance: Option<f64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    /// The highest number assigned so far. Numbers are never reused, so that a
    /// check in progress can't confuse a new search with a deleted one.
    #[serde(default)]
    last: u32,
    watches: Vec<Watch>,
}

/// Summary of a saved search.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Listed {
    pub(crate) id: u32,
    pub(crate) title: String,
    /// Last day to consider, if set.
    #[schemars(with = "Option<String>")]
    pub(crate) until: Option<Date>,
    /// Time of the last check.
    #[schemars(with = "Option<String>")]
    pub(crate) checked: Option<Timestamp>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Watches {
    pub(crate) watches: Vec<Listed>,
}

/// An appointment that wasn't available at the last check.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct News {
    /// Start time in the practice's local time.
    pub(crate) time: String,
    /// Name of the practitioner or practice.
    pub(crate) name: String,
    /// Appointment type.
    pub(crate) appointment_type: Option<String>,
    /// True if the appointment can only be requested on the website. The
    /// practice then accepts or declines the request.
    pub(crate) on_request: bool,
    pub(crate) address: Option<Address>,
    /// Distance from the search location in km.
    pub(crate) distance: Option<f64>,
    /// Doctolib profile page, where appointments can be booked.
    pub(crate) url: Option<String>,
}

/// Result of checking a saved search.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Checked {
    pub(crate) id: u32,
    pub(crate) title: String,
    /// Appointments that are new since the last check, sorted by time. For a
    /// search, this is each practitioner's first slot if it's new or earlier
    /// than before.
    pub(crate) new: Vec<News>,
    /// Whether the end date has passed. The search can be deleted.
    pub(crate) over: bool,
    /// Why the check failed.
    pub(crate) error: Option<ErrorBody>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Results {
    pub(crate) results: Vec<Checked>,
}

fn path() -> anyhow::Result<PathBuf> {
    let dir = dirs::state().context(settings::homeless())?;
    Ok(dir.join("watches.json"))
}

impl Stored {
    fn load() -> anyhow::Result<Self> {
        let path = path()?;
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            text => text.with_context(|| settings::unreadable(&path))?,
        };
        serde_json::from_str(&text).with_context(|| settings::broken(&path))
    }

    /// Germany if any of the selected searches is German, because only those
    /// use the session.
    fn country(&self, only: Option<u32>) -> Option<Country> {
        let selected = |watch: &&Watch| only.is_none_or(|id| watch.id == id);
        let countries = self.watches.iter().filter(selected);
        countries
            .map(|watch| watch.country)
            .max_by_key(|country| *country == Country::Germany)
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

/// Extracts the date from a time such as `2027-01-21T13:30:00.000+01:00`.
fn day(time: &str) -> &str {
    time.get(..10).unwrap_or(time)
}

fn missing(id: u32) -> Error {
    Error::NotFound(tr!(
        en: "there is no saved search {id}, see `doctolib watch`",
        de: "keine gespeicherte Suche {id}, siehe `doctolib watch`",
        fr: "aucune recherche enregistrée {id}, voir `doctolib watch`",
        it: "nessuna ricerca salvata {id}, vedi `doctolib watch`",
    ))
}

/// Saves a search. Runs it once to catch a misspelled name or URL right away.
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
            let kinds = wanted.appointment_types.join(&text::or());
            let parts = [&found.specialty.name, &query.location, &kinds];
            let parts = parts.into_iter().filter(|part| !part.is_empty());
            parts.cloned().collect::<Vec<_>>().join(", ")
        }
        What::Profile { query } => {
            (query.from, query.days) = (None, 1);
            let found = client.slots(query).await?;
            // Store the ID, because the name may match other types later.
            query.appointment_type = Some(found.appointment_type.id.to_string());
            format!("{}, {}", found.name, found.appointment_type.name)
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

/// The country whose client can check one or all saved searches.
pub(crate) fn country(only: Option<u32>) -> anyhow::Result<Option<Country>> {
    Ok(Stored::load()?.country(only))
}

/// Checks one or all saved searches and remembers the results.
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
            // Another process may have changed the list in the meantime.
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
    /// Number of days from today to the end date, or `None` if it has passed.
    fn days(&self, today: Date, usual: u32) -> Option<u32> {
        let Some(until) = self.until else {
            return Some(usual);
        };
        let days = today.until(until).map_or(-1, |span| span.get_days()) + 1;
        u32::try_from(days).ok().filter(|days| *days > 0)
    }

    /// Returns new appointments, or `None` if the end date has passed.
    async fn check(&mut self, client: &Client) -> Result<Option<Vec<News>>, Error> {
        let client = client.for_country(self.country)?;
        let Some(days) = self.days(client.today(), DAYS) else {
            return Ok(None);
        };
        let new = match self.what.clone() {
            What::Search {
                mut query,
                wanted,
                limit,
                block,
            } => {
                // If the number of days is limited, Doctolib sorts by
                // distance, which `earlier` relies on. Otherwise it sorts by
                // availability.
                let within = query.within.unwrap_or(MAX_WITHIN);
                query.within = Some(within.min(days));
                if block {
                    let list = Blocklist::load();
                    let list = list.map_err(|error| Error::InvalidInput(format!("{error:#}")))?;
                    query.blocked = list.slugs(self.country);
                }
                let found = client.earliest(&query, limit, None, &wanted).await?;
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

    /// Practitioners whose first slot is new or earlier than before.
    fn earlier(&mut self, found: Earliest) -> Vec<News> {
        let last = self.until.map(|day| day.to_string());
        let fits = |time: &str| last.as_ref().is_none_or(|last| day(time) <= &**last);
        // Anyone farther away than the practitioners we checked may just have
        // been pushed off the list, so keep their entry. Anyone closer who is
        // missing no longer has availability.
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
            // A slot counts as new when it changes from request-only to
            // bookable.
            let on_request = found.on_request;
            let better = |before: &First| time < before.time || (before.on_request && !on_request);
            if before.get(&key).is_none_or(better) {
                new.push(News {
                    time: time.clone(),
                    name: who.name,
                    appointment_type: who.appointment_type.map(|kind| kind.name),
                    on_request,
                    address: Some(who.address),
                    distance: who.distance,
                    url: who.url,
                });
            }
            firsts.insert(
                key,
                First {
                    time,
                    on_request,
                    distance,
                },
            );
        }
        self.firsts = firsts;
        new
    }

    /// Slots that weren't available before. Days beyond the last check's range
    /// don't count as new.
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
            appointment_type: Some(found.appointment_type.name.clone()),
            on_request: requests.contains(time),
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
    use doctolib_core::model::{Appointment, Location, SearchResult, SpecialtyName, TypeName};
    use jiff::civil::date;

    use super::*;

    #[test]
    fn needs_a_german_client_only_for_german_searches() {
        let watches = [Country::France, Country::Germany, Country::Italy];
        let watches = (1..).zip(watches).map(|(id, country)| Watch {
            id,
            country,
            ..watch(None)
        });
        let stored = Stored {
            last: 3,
            watches: watches.collect(),
        };
        assert_eq!(stored.country(None), Some(Country::Germany));
        assert_eq!(stored.country(Some(1)), Some(Country::France));
        assert_eq!(stored.country(Some(3)), Some(Country::Italy));
        assert_eq!(stored.country(Some(4)), None);
    }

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
    fn counts_the_remaining_days() {
        let today = date(2027, 1, 20);
        assert_eq!(watch(None).days(today, 60), Some(60));
        assert_eq!(watch(Some(date(2027, 1, 26))).days(today, 60), Some(7));
        assert_eq!(watch(Some(today)).days(today, 60), Some(1));
        assert_eq!(watch(Some(date(2027, 1, 19))).days(today, 60), None);
    }

    #[test]
    fn reports_new_slots_of_a_profile() {
        let mut watch = watch(None);
        // Days from 100 onwards are request-only.
        let mut find = |from: i8, free: &[u32]| {
            let (slots, requests): (Vec<u32>, Vec<u32>) = free.iter().partition(|day| **day < 100);
            let new = watch.added(Slots {
                name: "Praxis Muster".to_owned(),
                appointment_type: TypeName {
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
        // One slot is gone, another has opened up.
        assert_eq!(find(1, &[4, 5]), "04");
        assert_eq!(find(1, &[3, 4, 5]), "03");
        // The last check didn't cover the 11th.
        assert_eq!(find(2, &[3, 4, 5, 10, 11]), "10");
        // A request-only slot is reported once, and again when it becomes
        // bookable.
        assert_eq!(find(2, &[106]), "06");
        assert_eq!(find(2, &[106]), "");
        assert_eq!(find(2, &[6]), "06");
        assert_eq!(find(2, &[106]), "");
    }

    #[test]
    fn reports_practitioners_with_earlier_slots() {
        let mut watch = watch(Some(date(2027, 1, 20)));
        let mut find = |reach: Option<f64>, free: &[(&str, f64, u32)]| {
            let appointments = free.iter().map(|(name, distance, day)| Appointment {
                // Days from 100 onwards are request-only.
                time: time(*day % 100),
                substitute: None,
                on_request: *day >= 100,
                practitioner: practitioner(name, *distance),
            });
            let new = watch.earlier(Earliest {
                specialty: SpecialtyName {
                    slug: "zahnmedizin".to_owned(),
                    name: "Zahnarzt".to_owned(),
                },
                location: location(),
                checked: 2,
                total: 2,
                within: None,
                gender: None,
                radius: None,
                insurance: None,
                new_patient: false,
                age: None,
                appointment_types: Vec::new(),
                hours: None,
                until: None,
                reach,
                excluded: 0,
                blocked: 0,
                complete: true,
                appointments: appointments.collect(),
            });
            days(&new).join(" ")
        };
        // The last one is past the end date.
        let (a, b) = (("a", 1.0, 10), ("b", 2.0, 12));
        assert_eq!(find(None, &[a, b, ("c", 3.0, 21)]), "10 12");
        // A later slot isn't news: the first one was simply taken.
        assert_eq!(find(None, &[("a", 1.0, 11), b]), "");
        assert_eq!(find(None, &[a, b]), "10");
        assert_eq!(find(None, &[a]), "");
        assert_eq!(find(None, &[a, b]), "12");
        // Only one practitioner is checked now, so the other's status is
        // unknown.
        assert_eq!(find(Some(1.0), &[a]), "");
        assert_eq!(find(None, &[a, b]), "");
        // The closer one would have been checked, so nothing was available.
        assert_eq!(find(Some(2.0), &[b]), "");
        assert_eq!(find(Some(1.0), &[a]), "10");
        // A slot at the same time is news once it becomes bookable.
        assert_eq!(find(None, &[("d", 1.0, 111)]), "11");
        assert_eq!(find(None, &[("d", 1.0, 111)]), "");
        assert_eq!(find(None, &[("d", 1.0, 11)]), "11");
    }

    #[test]
    fn reads_searches_saved_with_older_names() {
        let old = serde_json::json!({ "search": {
            "query": { "speciality": "Zahnarzt", "place": "Musterstadt" },
            "wanted": { "reasons": ["Kontrolle"] }, "check": 5, "block": true,
        } });
        let read: What = serde_json::from_value(old).unwrap();
        let new = serde_json::to_value(read).unwrap()["search"].take();
        assert_eq!(new["query"]["specialty"], "Zahnarzt");
        assert_eq!(new["query"]["location"], "Musterstadt");
        assert_eq!(new["wanted"]["appointment_types"][0], "Kontrolle");
        assert_eq!(new["limit"], 5);
    }

    fn location() -> Location {
        serde_json::from_value(serde_json::json!({
            "name": "Musterstadt", "town": "Musterstadt", "latitude": 50.1, "longitude": 8.1,
            "area": { "south": 50.0, "north": 50.2, "west": 8.0, "east": 8.2 },
        }))
        .unwrap()
    }

    fn practitioner(name: &str, distance: f64) -> SearchResult {
        SearchResult {
            name: name.to_owned(),
            specialty: None,
            gender: None,
            address: Address::default(),
            distance: Some(distance),
            languages: Vec::new(),
            sector: None,
            telehealth: false,
            appointment_type: None,
            practice_id: None,
            url: None,
        }
    }
}
