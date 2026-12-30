//! Free appointments: of one profile, and the earliest ones at a place.

mod earliest;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::Value;

pub use earliest::Wanted;

use crate::keywords::full_name;
use crate::model::{ProfileDetails, ReasonName, Slots, Substitute, VisitReason};
use crate::{Age, Client, Country, Error, Hours};

const PATH: &str = "/availabilities.json";

/// The most days to list, about as far ahead as Doctolib takes bookings.
pub const MAX_DAYS: u32 = 180;
/// The most days Doctolib shows at once.
const WINDOW: u32 = 15;
/// The least number of days it accepts.
const MIN_DAYS: u32 = 2;

/// The kind of insurance of the patient.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize, schemars::JsonSchema,
)]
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

    /// The insurance with that name.
    pub fn from_name(name: &str) -> Option<Self> {
        let all = [Self::Public, Self::Private];
        all.into_iter().find(|insurance| insurance.name() == name)
    }
}

/// Which free appointments of a profile to list.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct SlotsQuery {
    /// The address of the profile. With `pid` in it, as in search results,
    /// only the appointments in that practice count.
    pub url: String,
    /// The kind of appointment: its number or a part of its name. Not needed
    /// if there is only one.
    pub reason: Option<String>,
    pub insurance: Option<Insurance>,
    /// Whether to list only what new patients of the practice can book.
    pub new_patient: bool,
    /// Only what somebody of this age can book.
    pub age: Option<Age>,
    /// The first day. Default today.
    pub from: Option<Date>,
    /// Only appointments when the user has time.
    pub hours: Hours,
    /// The number of days, 1 to [`MAX_DAYS`]. Each 15 need a request.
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
    /// Who stands in for the practitioner, with their times.
    substitution: Option<Value>,
    /// Times that the practice has to confirm.
    appointment_request_slots: Option<Vec<Slot>>,
}

/// A free time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Free {
    time: String,
    /// Who stands in for the practitioner then.
    substitute: Option<String>,
    /// Whether the practice has to confirm it.
    request: bool,
}

impl Day {
    /// The times of the day, with those that can only be requested.
    fn free(self) -> Vec<Free> {
        let substitution = self.substitution.unwrap_or_default();
        let has = |times: &Value, time: &str| {
            let mut times = times["slots"].as_array().into_iter().flatten();
            times.any(|slot| slot == time || slot["start_date"] == time)
        };
        let substitute = |time: &str| {
            let mut others = substitution.as_object().into_iter().flatten();
            let found = others.find(|(_, times)| has(times, time));
            found.map(|(name, _)| full_name(&[Some(name.clone())]))
        };
        let mut free = Vec::new();
        let requests = self.appointment_request_slots.unwrap_or_default();
        for (slots, request) in [(self.slots, false), (requests, true)] {
            free.extend(slots.into_iter().map(Slot::time).map(|time| Free {
                substitute: substitute(&time),
                time,
                request,
            }));
        }
        free
    }
}

/// The free times of some days.
struct Window {
    free: Vec<Free>,
    /// The first time after them that can be booked, if Doctolib names it.
    next: Option<String>,
    /// Whether nothing is free since the practice has not opened the days yet.
    not_yet_open: bool,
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
    /// Whether they can have times on request, which Doctolib does not count
    /// when it names the next free one.
    on_request: bool,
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
pub(crate) fn choose<'a>(
    profile: &'a ProfileDetails,
    query: &SlotsQuery,
    practice: Option<u64>,
) -> Result<&'a VisitReason, Error> {
    let bookable = |reason: &&VisitReason| {
        let insured = query
            .insurance
            .is_none_or(|insurance| insured(reason, insurance));
        let open = !reason
            .calendars(query.insurance, query.new_patient, query.age)
            .is_empty();
        insured && open && practice.is_none_or(|id| reason.practice_ids.contains(&id))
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
pub(crate) fn instant(time: &str) -> Result<Timestamp, Error> {
    time.parse().map_err(|_| Error::UnexpectedAnswer {
        path: PATH.to_owned(),
        reason: "a time that is none".to_owned(),
    })
}

/// The day of an appointment at the practice.
fn day_of(time: &str) -> Option<Date> {
    time.get(..10)?.parse().ok()
}

/// The number of the practice in the address of a search result.
pub(crate) fn practice_in(url: &str) -> Option<u64> {
    let (_, id) = url.split_once("pid=practice-")?;
    let end = id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len());
    id[..end].parse().ok()
}

/// Whether a kind of appointment can be booked with an insurance.
pub(crate) fn insured(reason: &VisitReason, insurance: Insurance) -> bool {
    reason.insurances.is_empty() || reason.insurances.iter().any(|i| i == insurance.name())
}

impl Client {
    /// Only Germany has kinds of insurances.
    fn check_insurance(&self, insurance: Option<Insurance>) -> Result<(), Error> {
        if insurance.is_some() && self.country != Country::Germany {
            let message = "only Germany has appointments by the kind of insurance";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        Ok(())
    }

    /// Today at the practices.
    pub fn today(&self) -> Date {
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
        if !(1..=MAX_DAYS).contains(&query.days) {
            let message = format!("the days must be 1 to {MAX_DAYS}");
            return Err(Error::InvalidInput(message));
        }
        self.check_insurance(query.insurance)?;
        query.hours.check()?;
        let profile = self.profile(&query.url).await?;
        let practice = practice_in(&query.url);
        let reason = choose(&profile, query, practice)?;
        self.free(&profile, reason, query, practice).await
    }

    /// The free appointments of one kind, in one practice or in all.
    pub(crate) async fn free(
        &self,
        profile: &ProfileDetails,
        reason: &VisitReason,
        query: &SlotsQuery,
        practice: Option<u64>,
    ) -> Result<Slots, Error> {
        let calendars = Calendars {
            reason: reason.id,
            agendas: &reason.calendars(query.insurance, query.new_patient, query.age),
            practices: match &practice {
                Some(practice) => std::slice::from_ref(practice),
                None => &reason.practice_ids,
            },
            insurance: query.insurance,
            on_request: profile.on_request,
        };
        let from = query.from.unwrap_or_else(|| self.today());
        let mut window = self.windows(&calendars, from, query.days).await?;
        let fits = |time: &String| query.hours.fit(time);
        window.free.retain(|free| fits(&free.time));
        let mut substitutes: Vec<Substitute> = Vec::new();
        for free in &window.free {
            let Some(name) = &free.substitute else {
                continue;
            };
            match substitutes.iter_mut().find(|other| other.name == *name) {
                Some(other) => other.slots.push(free.time.clone()),
                None => substitutes.push(Substitute {
                    name: name.clone(),
                    slots: vec![free.time.clone()],
                }),
            }
        }
        let (requests, slots): (Vec<_>, Vec<_>) =
            window.free.into_iter().partition(|free| free.request);
        let times = |free: Vec<Free>| free.into_iter().map(|free| free.time).collect();
        Ok(Slots {
            visit_reason: ReasonName {
                id: reason.id,
                name: reason.name.clone(),
            },
            name: profile.name.clone(),
            from,
            days: query.days,
            slots: times(slots),
            substitutes,
            requests: times(requests),
            next_slot: window.next.filter(fits),
            hours: Some(query.hours.clone()).filter(|hours| !hours.any()),
            not_yet_open: window.not_yet_open,
            url: profile.url.clone(),
        })
    }

    /// The free times on these days. Asks for as many days at once as Doctolib
    /// shows.
    async fn windows(
        &self,
        calendars: &Calendars<'_>,
        from: Date,
        days: u32,
    ) -> Result<Window, Error> {
        let end = from.saturating_add(jiff::Span::new().days(days));
        let mut free = Vec::new();
        let mut start = from;
        loop {
            let left = start.until(end).map_or(0, |left| left.get_days());
            let left = u32::try_from(left).unwrap_or(0).min(WINDOW);
            let answer = self.availabilities(calendars, start, left).await?;
            let mut found = answer.availabilities.into_iter();
            let before = free.len();
            let shown = found.by_ref().take(left as usize);
            free.extend(shown.flat_map(Day::free));
            // For a single day, Doctolib answers with the next one as well.
            let later = found.flat_map(|day| day.slots).map(Slot::time).next();
            let next = later.or(answer.next_slot);
            let closed = answer.reason.as_deref() == Some("not_opened_availability");

            start = start.saturating_add(jiff::Span::new().days(left));
            if free.len() == before && !calendars.on_request {
                // The days until the next time are empty.
                let day = next.as_deref().and_then(day_of);
                start = start.max(day.unwrap_or(start));
            }
            if start >= end || closed {
                let not_yet_open = closed && free.is_empty();
                return Ok(Window {
                    free,
                    next,
                    not_yet_open,
                });
            }
        }
    }
}
