//! Free appointments: of one profile, and the earliest ones at a place.

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;

use crate::model::{Appointment, Earliest, ProfileDetails, ReasonName, Slots, VisitReason};
use crate::{Client, Country, Error, SearchQuery};

const PATH: &str = "/availabilities.json";

/// The days Doctolib shows at once.
const DAYS: std::ops::RangeInclusive<u32> = 1..=15;
/// The least number of days it accepts.
const MIN_DAYS: u32 = 2;
/// The most practitioners [`Client::earliest`] checks.
const MAX_CHECK: usize = 50;

/// The kind of insurance of the patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Insurance {
    Public,
    Private,
}

impl Insurance {
    /// The name on Doctolib.
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }
}

/// Which free appointments of a profile to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlotsQuery {
    /// The address of the profile. With `pid` in it, as in search results,
    /// only the appointments in that practice count.
    pub url: String,
    /// The kind of appointment: its number or a part of its name. Not needed
    /// if there is only one.
    pub reason: Option<String>,
    pub insurance: Option<Insurance>,
    /// The first day. Default today.
    pub from: Option<Date>,
    /// The number of days, 1 to 15.
    pub days: u32,
}

#[derive(Deserialize)]
struct Answer {
    availabilities: Vec<Day>,
    next_slot: Option<String>,
    reason: Option<String>,
}

#[derive(Deserialize)]
struct Day {
    slots: Vec<Slot>,
}

/// A free appointment: its time, or an object with it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Slot {
    Time(String),
    Steps { start_date: String },
}

impl Slot {
    fn time(self) -> String {
        match self {
            Self::Time(time) | Self::Steps { start_date: time } => time,
        }
    }
}

/// The calendars to ask for a kind of appointment.
struct Calendars<'a> {
    reason: u64,
    agendas: &'a [u64],
    practices: &'a [u64],
    insurance: Option<Insurance>,
}

/// Numbers the way Doctolib wants them.
fn numbers(ids: &[u64]) -> String {
    let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
    ids.join("-")
}

/// The kinds of appointments that fit `query`: the one with that number or
/// name, else all whose name has it as a part.
fn fitting<'a>(reasons: &[&'a VisitReason], query: &str) -> Vec<&'a VisitReason> {
    let query = query.trim().to_lowercase();
    let exact = |reason: &&&VisitReason| {
        reason.id.to_string() == query || reason.name.to_lowercase() == query
    };
    let exact: Vec<_> = reasons.iter().filter(exact).copied().collect();
    if !exact.is_empty() {
        return exact;
    }
    let part = |reason: &&&VisitReason| reason.name.to_lowercase().contains(&query);
    reasons.iter().filter(part).copied().collect()
}

/// The kind of appointment to list: the only one that fits the query.
fn choose<'a>(
    profile: &'a ProfileDetails,
    query: &SlotsQuery,
    practice: Option<u64>,
) -> Result<&'a VisitReason, Error> {
    let bookable = |reason: &&VisitReason| {
        let insured = query.insurance.is_none_or(|insurance| {
            reason.insurances.is_empty() || reason.insurances.iter().any(|i| i == insurance.name())
        });
        insured && practice.is_none_or(|id| reason.practice_ids.contains(&id))
    };
    let all: Vec<&VisitReason> = profile.visit_reasons.iter().filter(bookable).collect();
    let text = query.reason.as_deref().unwrap_or_default();
    let found = if text.trim().is_empty() {
        all.clone()
    } else {
        fitting(&all, text)
    };
    let names = |reasons: &[&VisitReason]| {
        let names = reasons.iter().map(|r| format!("{} {}", r.id, r.name));
        names.collect()
    };
    match &found[..] {
        [reason] => Ok(reason),
        [] => Err(Error::UnknownReason {
            candidates: names(&all),
        }),
        several => Err(Error::AmbiguousReason {
            candidates: names(several),
        }),
    }
}

/// The time of an appointment, to compare it.
fn instant(time: &str) -> Result<Timestamp, Error> {
    time.parse().map_err(|_| Error::UnexpectedAnswer {
        path: PATH.to_owned(),
        reason: "a time that is none".to_owned(),
    })
}

/// The number of the practice in the address of a search result.
fn practice_in(url: &str) -> Option<u64> {
    let (_, id) = url.split_once("pid=practice-")?;
    let end = id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len());
    id[..end].parse().ok()
}

impl Client {
    /// Today at the practices.
    fn today(&self) -> Date {
        let zone = self.country.time_zone();
        zone.to_datetime(Timestamp::now()).date()
    }

    async fn availabilities(
        &self,
        calendars: &Calendars<'_>,
        from: Date,
        days: u32,
    ) -> Result<Answer, Error> {
        let mut query = vec![
            ("start_date", from.to_string()),
            ("visit_motive_ids", calendars.reason.to_string()),
            ("agenda_ids", numbers(calendars.agendas)),
            ("practice_ids", numbers(calendars.practices)),
            ("limit", days.max(MIN_DAYS).to_string()),
        ];
        if let Some(insurance) = calendars.insurance {
            query.push(("insurance_sector", insurance.name().to_owned()));
        }
        self.doctolib.get(PATH, &query).await
    }

    /// The free appointments of a profile.
    pub async fn slots(&self, query: &SlotsQuery) -> Result<Slots, Error> {
        if !DAYS.contains(&query.days) {
            return Err(Error::InvalidInput("the days must be 1 to 15".to_owned()));
        }
        if query.insurance.is_some() && self.country != Country::Germany {
            let message = "only Germany has appointments by the kind of insurance";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let profile = self.profile(&query.url).await?;
        let practice = practice_in(&query.url);
        let reason = choose(&profile, query, practice)?;
        let calendars = Calendars {
            reason: reason.id,
            agendas: &reason.agenda_ids,
            practices: match &practice {
                Some(practice) => std::slice::from_ref(practice),
                None => &reason.practice_ids,
            },
            insurance: query.insurance,
        };
        let from = query.from.unwrap_or_else(|| self.today());
        let answer = self.availabilities(&calendars, from, query.days).await?;
        let mut days = answer.availabilities.into_iter();
        let slots = days.by_ref().take(query.days as usize);
        let slots = slots.flat_map(|day| day.slots).map(Slot::time).collect();
        // For a single day, Doctolib answers with the next one as well.
        let later = days.flat_map(|day| day.slots).map(Slot::time).next();
        Ok(Slots {
            visit_reason: ReasonName {
                id: reason.id,
                name: reason.name.clone(),
            },
            name: profile.name,
            from,
            days: query.days,
            slots,
            next_slot: later.or(answer.next_slot),
            not_yet_open: answer.reason.as_deref() == Some("not_opened_availability"),
            url: profile.url,
        })
    }

    /// The earliest free appointments of the first `check` practitioners of
    /// a search, from today or `from` on, the earliest first.
    pub async fn earliest(
        &self,
        query: &SearchQuery,
        check: usize,
        from: Option<Date>,
    ) -> Result<Earliest, Error> {
        if !(1..=MAX_CHECK).contains(&check) {
            let message = format!("the number of practitioners must be 1 to {MAX_CHECK}");
            return Err(Error::InvalidInput(message));
        }
        let from = from.unwrap_or_else(|| self.today());
        let mut query = query.clone();
        query.page = 1;
        let first = self.search(&query).await?;
        // Further pages search the same, without looking it up again.
        let (speciality, place, total) = (first.speciality, first.place, first.total);
        let mut results = first.results;
        while results.len() < check && (results.len() as u64) < total {
            query.page += 1;
            let page = self.search_keyword(&speciality, &place, &query).await?;
            if page.results.is_empty() {
                break;
            }
            results.extend(page.results);
        }
        results.truncate(check);

        let checked = results.len();
        let mut found = Vec::new();
        for practitioner in results {
            let Some(reason) = &practitioner.visit_reason else {
                continue;
            };
            let calendars = Calendars {
                reason: reason.id,
                agendas: &reason.agenda_ids,
                practices: practitioner.practice_id.as_slice(),
                insurance: None,
            };
            let answer = self.availabilities(&calendars, from, MIN_DAYS).await?;
            let slots = answer.availabilities.into_iter().flat_map(|day| day.slots);
            if let Some(time) = slots.map(Slot::time).next().or(answer.next_slot) {
                found.push((instant(&time)?, Appointment { time, practitioner }));
            }
        }
        found.sort_by_key(|(instant, _)| *instant);
        Ok(Earliest {
            speciality,
            place,
            total,
            checked,
            appointments: found.into_iter().map(|(_, found)| found).collect(),
        })
    }
}
