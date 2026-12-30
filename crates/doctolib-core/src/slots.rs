//! Free appointments: of one profile, and the earliest ones at a place.

use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;

use crate::model::{
    Appointment, Earliest, Keyword, Place, ProfileDetails, ReasonName, Search, SearchResult, Slots,
    VisitReason,
};
use crate::{Client, Country, Error, SearchQuery};

const PATH: &str = "/availabilities.json";

/// The days Doctolib shows at once.
const DAYS: std::ops::RangeInclusive<u32> = 1..=15;
/// The least number of days it accepts.
const MIN_DAYS: u32 = 2;
/// The most practitioners [`Client::earliest`] checks.
const MAX_CHECK: usize = 50;

/// The days within which [`Client::earliest`] looks for appointments, one
/// after the other, and then everybody.
const SOON: [Option<u32>; 4] = [Some(1), Some(3), Some(14), None];

/// Whom [`Client::earliest`] checks.
struct Candidates {
    speciality: Keyword,
    place: Place,
    practitioners: Vec<SearchResult>,
    /// How many there are in the last window.
    total: u64,
    within: Option<u32>,
    /// The first window with anybody.
    first: Option<u32>,
    /// Whether everybody in the first window is among them.
    complete: bool,
}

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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
        let insured = query
            .insurance
            .is_none_or(|insurance| insured(reason, insurance));
        let open = !reason
            .calendars(query.insurance, query.new_patient)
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

/// Whether a kind of appointment can be booked with an insurance.
fn insured(reason: &VisitReason, insurance: Insurance) -> bool {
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

    /// The calendars of a search result that the patient can book. `None` if
    /// there is none. Only the profile tells; the search does not. What no
    /// profile confirms does not count.
    async fn open(
        &self,
        result: &SearchResult,
        insurance: Option<Insurance>,
        new_patient: bool,
    ) -> Result<Option<Vec<u64>>, Error> {
        let (Some(url), Some(matched)) = (&result.url, &result.visit_reason) else {
            return Ok(None);
        };
        let profile = match self.profile(url).await {
            Err(Error::NotFound(_) | Error::Gone(_)) => return Ok(None),
            profile => profile?,
        };
        let mut reasons = profile.visit_reasons.iter();
        let reason = reasons.find(|reason| {
            reason.id == matched.id && insurance.is_none_or(|insurance| insured(reason, insurance))
        });
        Ok(reason.and_then(|reason| {
            let open = reason.calendars(insurance, new_patient);
            let closed = |id: &u64| reason.agenda_ids.contains(id) && !open.contains(id);
            let mut calendars = matched.agenda_ids.clone();
            calendars.retain(|id| !closed(id));
            (!open.is_empty() && !calendars.is_empty()).then_some(calendars)
        }))
    }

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

    /// The first free time in some calendars.
    async fn first(&self, calendars: &Calendars<'_>, from: Date) -> Result<Option<String>, Error> {
        let answer = self.availabilities(calendars, from, MIN_DAYS).await?;
        let slots = answer.availabilities.into_iter().flat_map(|day| day.slots);
        Ok(slots.map(Slot::time).next().or(answer.next_slot))
    }

    /// The free appointments of a profile.
    pub async fn slots(&self, query: &SlotsQuery) -> Result<Slots, Error> {
        if !DAYS.contains(&query.days) {
            return Err(Error::InvalidInput("the days must be 1 to 15".to_owned()));
        }
        self.check_insurance(query.insurance)?;
        let profile = self.profile(&query.url).await?;
        let practice = practice_in(&query.url);
        let reason = choose(&profile, query, practice)?;
        let calendars = Calendars {
            reason: reason.id,
            agendas: &reason.calendars(query.insurance, query.new_patient),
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

    /// The earliest free appointments, the earliest first, from today or
    /// `from` on. Checks at most `check` practitioners.
    ///
    /// Starts with those who have an appointment soon, unless the query or
    /// `from` says otherwise. With an insurance or for new patients, it
    /// leaves out the appointments that they cannot book, which takes another
    /// request for each practitioner with a free one.
    pub async fn earliest(
        &self,
        query: &SearchQuery,
        check: usize,
        from: Option<Date>,
        insurance: Option<Insurance>,
        new_patient: bool,
    ) -> Result<Earliest, Error> {
        self.check_insurance(insurance)?;
        if !(1..=MAX_CHECK).contains(&check) {
            let message = format!("the number of practitioners must be 1 to {MAX_CHECK}");
            return Err(Error::InvalidInput(message));
        }
        let today = self.today();
        let from = from.unwrap_or(today);
        let windows = match query.within {
            Some(_) => &[query.within][..],
            None if from > today => &[None],
            None => &SOON,
        };
        let candidates = self.candidates(query, check, windows).await?;

        let checked = candidates.practitioners.len();
        let mut found = Vec::new();
        let mut left_out = 0;
        for practitioner in candidates.practitioners {
            let Some(reason) = &practitioner.visit_reason else {
                continue;
            };
            let mut calendars = Calendars {
                reason: reason.id,
                agendas: &reason.agenda_ids,
                practices: practitioner.practice_id.as_slice(),
                insurance,
            };
            let mut time = self.first(&calendars, from).await?;
            if time.is_some() && (insurance.is_some() || new_patient) {
                let open = self.open(&practitioner, insurance, new_patient).await?;
                // The time can be in a calendar that is closed to them.
                time = match &open {
                    None => None,
                    Some(open) if open.len() == reason.agenda_ids.len() => time,
                    Some(open) => {
                        calendars.agendas = open;
                        self.first(&calendars, from).await?
                    }
                };
                left_out += usize::from(time.is_none());
            }
            if let Some(time) = time {
                found.push((instant(&time)?, Appointment { time, practitioner }));
            }
        }
        found.sort_by_key(|(instant, _)| *instant);
        // An appointment can be gone since the search. Then somebody of a later
        // window can be the earliest.
        let confirmed = candidates.first.is_none_or(|days| {
            let end = Timestamp::now() + Duration::from_hours(24 * u64::from(days));
            found.first().is_some_and(|(instant, _)| *instant <= end)
        });
        Ok(Earliest {
            speciality: candidates.speciality,
            place: candidates.place,
            checked,
            total: candidates.total,
            within: candidates.within,
            gender: query.gender,
            insurance,
            new_patient,
            left_out,
            complete: candidates.complete && confirmed,
            appointments: found.into_iter().map(|(_, found)| found).collect(),
        })
    }

    /// The practitioners to check: those of the first window, then those
    /// that further windows add, until there are `check`.
    async fn candidates(
        &self,
        query: &SearchQuery,
        check: usize,
        windows: &[Option<u32>],
    ) -> Result<Candidates, Error> {
        let mut query = SearchQuery {
            within: windows[0],
            page: 1,
            ..query.clone()
        };
        let mut page = self.search_everybody(&query).await?;
        let (speciality, place) = (page.speciality.clone(), page.place.clone());
        let mut practitioners = Vec::new();
        let mut first = None;
        let mut windows = windows[1..].iter();
        loop {
            let total = page.total;
            let all = self.collect(page, &mut query, check, &mut practitioners);
            let all = all.await?;
            // The first window with anybody has the earliest appointment.
            if first.is_none() && !(all && practitioners.is_empty()) {
                first = Some((query.within, all && practitioners.len() <= check));
            }
            let next = windows.next().filter(|_| practitioners.len() < check);
            let Some(next) = next else {
                practitioners.truncate(check);
                let (first, complete) = first.unwrap_or((None, true));
                return Ok(Candidates {
                    speciality,
                    place,
                    practitioners,
                    total,
                    within: query.within,
                    first,
                    complete,
                });
            };
            // The same search again, without looking up its terms.
            query.within = *next;
            query.page = 1;
            page = self.search_keyword(&speciality, &place, &query).await?;
        }
    }

    /// Adds the practitioners of `page` and the pages after it, until there
    /// are `check`. Returns whether these were all pages.
    async fn collect(
        &self,
        mut page: Search,
        query: &mut SearchQuery,
        check: usize,
        practitioners: &mut Vec<SearchResult>,
    ) -> Result<bool, Error> {
        let mut read = 0;
        loop {
            let count = page.results.len() as u64;
            read += count;
            for result in page.results {
                // Somebody of an earlier window comes again in a later one.
                let new = !practitioners.iter().any(|known| same(known, &result));
                if new && query.fits(&result) {
                    practitioners.push(result);
                }
            }
            let all = read >= page.total;
            if all || count == 0 || practitioners.len() >= check {
                return Ok(all);
            }
            query.page += 1;
            let (speciality, place) = (page.speciality, page.place);
            page = self.search_keyword(&speciality, &place, query).await?;
        }
    }
}

/// Whether two results are the same practitioner in the same practice.
/// Without an address, the kind of appointment and its calendars tell.
fn same(a: &SearchResult, b: &SearchResult) -> bool {
    let known = a.url.is_some() || a.visit_reason == b.visit_reason;
    known && (&a.url, a.practice_id) == (&b.url, b.practice_id)
}
