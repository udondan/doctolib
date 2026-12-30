//! The earliest free appointments at a place.

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;

use super::{Calendars, Day, Free, Insurance, MIN_DAYS, WINDOW, day_of, instant, insured};
use crate::model::{
    Appointment, Earliest, Keyword, MatchedReason, Place, Search, SearchResult, VisitReason,
};
use crate::search::check_within;
use crate::{Client, Error, Hours, SearchQuery};

/// The most practitioners [`Client::earliest`] checks.
const MAX_CHECK: usize = 50;

/// The days within which [`Client::earliest`] looks for appointments, one
/// after the other, and then everybody.
const SOON: [Option<u32>; 4] = [Some(1), Some(3), Some(14), None];

/// On how many days [`Client::earliest`] looks for appointments that fit the
/// hours. Each 15 need a request for each practitioner.
const HOURS_DAYS: u32 = 60;

/// Whom [`Client::earliest`] checks.
struct Candidates {
    speciality: Keyword,
    place: Place,
    practitioners: Vec<SearchResult>,
    /// How many the user does not want to see.
    blocked: usize,
    /// How many there are in the last window.
    total: u64,
    within: Option<u32>,
    /// The first window with anybody.
    first: Option<u32>,
    /// Whether everybody in the first window is among them.
    complete: bool,
}

/// Which appointments [`Client::earliest`] looks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wanted {
    /// Only kinds of appointments with one of these in their name, as whole
    /// words: `Sprechstunde` fits `Dermatologische Sprechstunde`, but not
    /// `Allergiesprechstunde`. Without any, it is the kind that Doctolib picks
    /// for the search.
    pub reasons: Vec<String>,
    /// Only what can be booked with this insurance.
    pub insurance: Option<Insurance>,
    /// Only what new patients of the practice can book.
    pub new_patient: bool,
    /// Only appointments when the user has time. It looks for them on
    /// [`HOURS_DAYS`] days, or as many as the search says.
    pub hours: Hours,
}

/// The days on which to look for a first appointment. The last one matters only
/// for hours.
struct Look {
    from: Date,
    until: Date,
    /// When the time that the user gave ends.
    end: Option<Timestamp>,
}

/// The first free time of a practitioner.
enum First {
    Time(Free),
    /// There is none.
    Nothing,
    /// The practitioner has no appointments that are wanted.
    LeftOut,
}

/// The time that many days from now.
fn soon(days: u32) -> Timestamp {
    Timestamp::now() + Duration::from_hours(24 * u64::from(days))
}

/// Whether `name` has `text` in it, as whole words.
fn has_words(name: &str, text: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(|c: char| !c.is_alphanumeric());
        let words = words.filter(|word| !word.is_empty());
        words.map(str::to_lowercase).collect()
    };
    let (name, text) = (words(name), words(text));
    !text.is_empty() && name.windows(text.len()).any(|part| part == text)
}

/// Whether a practice takes a kind of appointment for an insurance. If the
/// profile names no insurances, the search can tell that it is private.
fn covers(result: &SearchResult, reason: &VisitReason, insurance: Option<Insurance>) -> bool {
    let sector = result.sector.as_deref().unwrap_or_default();
    let private = reason.insurances.is_empty() && sector.to_lowercase().starts_with("nur_privat");
    match insurance {
        Some(Insurance::Public) if private => false,
        Some(insurance) => insured(reason, insurance),
        None => true,
    }
}

/// Whether two results are the same practitioner in the same practice.
/// Without an address, the kind of appointment and its calendars tell.
fn same(a: &SearchResult, b: &SearchResult) -> bool {
    let known = a.url.is_some() || a.visit_reason == b.visit_reason;
    known && (&a.url, a.practice_id) == (&b.url, b.practice_id)
}

impl Client {
    /// The earliest free appointments, the earliest first, from today or
    /// `from` on. Checks at most `check` practitioners.
    ///
    /// Starts with those who have an appointment soon, unless the query or
    /// `from` says otherwise. With an insurance or for new patients, it
    /// leaves out the appointments that they cannot book, which takes another
    /// request for each practitioner with a free one. For kinds of
    /// appointments by name, it checks everybody in the order of the search.
    pub async fn earliest(
        &self,
        query: &SearchQuery,
        check: usize,
        from: Option<Date>,
        wanted: &Wanted,
    ) -> Result<Earliest, Error> {
        self.check_insurance(wanted.insurance)?;
        if !(1..=MAX_CHECK).contains(&check) {
            let message = format!("the number of practitioners must be 1 to {MAX_CHECK}");
            return Err(Error::InvalidInput(message));
        }
        wanted.hours.check()?;
        let today = self.today();
        let from = from.unwrap_or(today);
        // Doctolib knows who has an appointment soon only for the kind that it
        // picks itself.
        let own = !wanted.reasons.is_empty();
        check_within(query.within)?;
        // It knows nothing about hours either.
        let hours = !wanted.hours.any();
        let end = query.within.filter(|_| own || hours).map(soon);
        // The last one of the days within which to look ends at this time of the
        // day, so it is the day after them.
        let days = query.within.map_or(HOURS_DAYS, |days| days + 1);
        let look = Look {
            from,
            until: from.saturating_add(jiff::Span::new().days(days)),
            end,
        };
        let windows = match query.within {
            _ if own => &[None],
            Some(_) => &[query.within][..],
            None if from > today || hours => &[None],
            None => &SOON,
        };
        let candidates = self.candidates(query, check, windows).await?;

        let checked = candidates.practitioners.len();
        let distances = candidates
            .practitioners
            .iter()
            .filter_map(|one| one.distance);
        let reach = distances.reduce(f64::max).filter(|_| !candidates.complete);
        let mut found = Vec::new();
        let mut left_out = 0;
        for mut practitioner in candidates.practitioners {
            let first = if own {
                self.first_of(&mut practitioner, &look, wanted).await?
            } else {
                self.first_picked(&practitioner, &look, wanted).await?
            };
            match first {
                First::Time(free) => found.push((
                    instant(&free.time)?,
                    Appointment {
                        time: free.time,
                        substitute: free.substitute,
                        request: free.request,
                        practitioner,
                    },
                )),
                First::Nothing => {}
                First::LeftOut => left_out += 1,
            }
        }
        found.retain(|(instant, _)| end.is_none_or(|end| *instant <= end));
        found.sort_by_key(|(instant, _)| *instant);
        // An appointment can be gone since the search. Then somebody of a later
        // window can be the earliest.
        let confirmed = candidates.first.is_none_or(|days| {
            let first = found.first();
            first.is_some_and(|(instant, _)| *instant <= soon(days)) || hours
        });
        Ok(Earliest {
            speciality: candidates.speciality,
            place: candidates.place,
            checked,
            total: candidates.total,
            within: candidates.within,
            gender: query.gender,
            radius: query.radius,
            insurance: wanted.insurance,
            new_patient: wanted.new_patient,
            reasons: wanted.reasons.clone(),
            hours: hours.then(|| wanted.hours.clone()),
            until: hours.then(|| look.until.saturating_sub(jiff::Span::new().days(1))),
            reach,
            left_out,
            blocked: candidates.blocked,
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
        let (mut practitioners, mut blocked) = (Vec::new(), HashSet::new());
        let mut first = None;
        let mut windows = windows[1..].iter();
        loop {
            let total = page.total;
            let found = (&mut practitioners, &mut blocked);
            let all = self.collect(page, &mut query, check, found).await?;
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
                    blocked: blocked.len(),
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
    /// are `check`, and the addresses of blocked ones. Returns whether these
    /// were all pages.
    async fn collect(
        &self,
        mut page: Search,
        query: &mut SearchQuery,
        check: usize,
        (practitioners, blocked): (&mut Vec<SearchResult>, &mut HashSet<Option<String>>),
    ) -> Result<bool, Error> {
        let mut read = 0;
        loop {
            let count = page.results.len() as u64;
            read += count;
            let beyond = count > 0 && query.beyond(&page.results);
            for result in page.results {
                // Somebody of an earlier window comes again in a later one.
                let new = !practitioners.iter().any(|known| same(known, &result));
                if !new || !query.fits(&result) {
                    continue;
                }
                if query.blocks(&result) {
                    blocked.insert(result.url);
                } else {
                    practitioners.push(result);
                }
            }
            let all = read >= page.total || beyond;
            if all || count == 0 || practitioners.len() >= check {
                return Ok(all);
            }
            query.page += 1;
            let (speciality, place) = (page.speciality, page.place);
            page = self.search_keyword(&speciality, &place, query).await?;
        }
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
        let reason =
            reasons.find(|reason| reason.id == matched.id && covers(result, reason, insurance));
        Ok(reason.and_then(|reason| {
            let open = reason.calendars(insurance, new_patient);
            let closed = |id: &u64| reason.agenda_ids.contains(id) && !open.contains(id);
            let mut calendars = matched.agenda_ids.clone();
            calendars.retain(|id| !closed(id));
            (!open.is_empty() && !calendars.is_empty()).then_some(calendars)
        }))
    }

    /// The first time of the kind of appointment that Doctolib picked.
    async fn first_picked(
        &self,
        practitioner: &SearchResult,
        look: &Look,
        wanted: &Wanted,
    ) -> Result<First, Error> {
        let Some(reason) = &practitioner.visit_reason else {
            return Ok(First::Nothing);
        };
        let Wanted {
            insurance,
            new_patient,
            ..
        } = *wanted;
        let mut calendars = Calendars {
            reason: reason.id,
            agendas: &reason.agenda_ids,
            practices: practitioner.practice_id.as_slice(),
            insurance,
            // Only the profile knows it, and that would be another request.
            on_request: false,
        };
        let Some(time) = self.first(&calendars, look, &wanted.hours).await? else {
            return Ok(First::Nothing);
        };
        if insurance.is_none() && !new_patient {
            return Ok(First::Time(time));
        }
        let open = self.open(practitioner, insurance, new_patient).await?;
        let time = match &open {
            None => None,
            Some(open) if open.len() == reason.agenda_ids.len() => Some(time),
            // The time can be in a calendar that is closed to them.
            Some(open) => {
                calendars.agendas = open;
                self.first(&calendars, look, &wanted.hours).await?
            }
        };
        Ok(time.map_or(First::LeftOut, First::Time))
    }

    /// The first time of the kinds of appointments with the names that are
    /// wanted. Puts the kind into the result.
    async fn first_of(
        &self,
        practitioner: &mut SearchResult,
        look: &Look,
        wanted: &Wanted,
    ) -> Result<First, Error> {
        let Some(url) = &practitioner.url else {
            return Ok(First::LeftOut);
        };
        let profile = match self.profile(url).await {
            Err(Error::NotFound(_) | Error::Gone(_)) => return Ok(First::LeftOut),
            profile => profile?,
        };
        let practice = practitioner.practice_id;
        let open = |reason: &VisitReason| reason.calendars(wanted.insurance, wanted.new_patient);
        let fits = |reason: &VisitReason| {
            let named = wanted
                .reasons
                .iter()
                .any(|text| has_words(&reason.name, text));
            named
                && covers(practitioner, reason, wanted.insurance)
                && practice.is_none_or(|id| reason.practice_ids.contains(&id))
                && !open(reason).is_empty()
        };
        let mut reasons = profile.visit_reasons;
        reasons.retain(fits);
        let nothing = if reasons.is_empty() {
            First::LeftOut
        } else {
            First::Nothing
        };
        let mut found = Vec::new();
        for reason in reasons {
            let agendas = open(&reason);
            let practices = practice.map_or(reason.practice_ids, |id| vec![id]);
            let calendars = Calendars {
                reason: reason.id,
                agendas: &agendas,
                practices: &practices,
                insurance: wanted.insurance,
                on_request: profile.on_request,
            };
            if let Some(time) = self.first(&calendars, look, &wanted.hours).await? {
                let reason = MatchedReason {
                    id: reason.id,
                    name: reason.name,
                    new_patients: None,
                    price: reason.price,
                    agenda_ids: agendas,
                };
                found.push((instant(&time.time)?, time, reason));
            }
        }
        let first = found
            .into_iter()
            .min_by_key(|(instant, free, _)| (free.request, *instant));
        Ok(first.map_or(nothing, |(_, time, reason)| {
            practitioner.visit_reason = Some(reason);
            First::Time(time)
        }))
    }

    /// The first free time in some calendars.
    async fn first(
        &self,
        calendars: &Calendars<'_>,
        look: &Look,
        hours: &Hours,
    ) -> Result<Option<Free>, Error> {
        let later = |time: String| Free {
            time,
            substitute: None,
            request: false,
        };
        // The next one can be long after the end.
        let late = |time: &str| {
            let end = look.end;
            end.is_some_and(|end| instant(time).is_ok_and(|time| time > end))
        };
        if hours.any() {
            let answer = self.availabilities(calendars, look.from, MIN_DAYS).await?;
            let free = answer.availabilities.into_iter().flat_map(Day::free);
            let (requests, mut slots): (Vec<_>, Vec<_>) = free.partition(|free| free.request);
            let first = slots.drain(..).next();
            // What can be booked goes before what can only be requested.
            let first = first.or_else(|| answer.next_slot.map(later));
            let first = first.filter(|free| !late(&free.time));
            return Ok(first.or_else(|| requests.into_iter().next()));
        }
        let mut start = look.from;
        // Shown only if nothing can be booked until the end.
        let mut requested = None;
        while start < look.until {
            let left = start.until(look.until).map_or(0, |left| left.get_days());
            let days = WINDOW.min(u32::try_from(left).unwrap_or(0));
            let end = start.saturating_add(jiff::Span::new().days(days));
            let window = self.windows(calendars, start, days).await?;
            let (empty, next) = (window.free.is_empty(), window.next);
            let found = window.free.into_iter().chain(next.clone().map(later));
            // The next one can be after the last day.
            let soon = |time: &str| day_of(time).is_none_or(|day| day < look.until);
            let soon = |time: &str| soon(time) && !late(time);
            let fits = |free: &Free| hours.fit(&free.time) && soon(&free.time);
            let (requests, bookable): (Vec<_>, Vec<_>) =
                found.filter(fits).partition(|free| free.request);
            if let Some(free) = bookable.into_iter().next() {
                return Ok(Some(free));
            }
            requested = requested.or_else(|| requests.into_iter().next());
            // The days until the next time are empty.
            let day = next
                .as_deref()
                .and_then(day_of)
                .filter(|_| empty && !calendars.on_request);
            start = day.map_or(end, |day| day.max(end));
            if window.not_yet_open {
                break;
            }
        }
        Ok(requested)
    }
}
