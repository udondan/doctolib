//! Finds the earliest available appointments at a location.

mod first;

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;

use super::{Calendars, Free, Insurance, instant, insured};
use crate::model::{
    Appointment, AppointmentType, Earliest, Location, MatchedType, Search, SearchResult,
    SpecialtyName,
};
use crate::search::check_within;
use crate::{Age, Client, Error, Hours, SearchQuery, tr};
use first::Look;

/// Maximum number of practitioners [`Client::earliest`] checks.
const MAX_LIMIT: usize = 50;

/// Search windows in days. [`Client::earliest`] tries them in order and then
/// falls back to everyone.
const SOON: [Option<u32>; 4] = [Some(1), Some(3), Some(14), None];

/// How many days [`Client::earliest`] searches when filtering by hours. Every
/// 15 days take one request per practitioner.
const HOURS_DAYS: u32 = 60;

/// The practitioners [`Client::earliest`] will check.
struct Candidates {
    specialty: SpecialtyName,
    location: Location,
    practitioners: Vec<SearchResult>,
    /// Number of practitioners the user has blocked.
    blocked: usize,
    /// Number of practitioners in the last window.
    total: u64,
    within: Option<u32>,
    /// The first window that contains anyone.
    first: Option<u32>,
    /// Whether this includes everyone from the first window.
    complete: bool,
}

/// Which appointments [`Client::earliest`] looks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Wanted {
    /// Only appointment types with one of these in their name. Matches whole
    /// words: `Sprechstunde` matches `Dermatologische Sprechstunde` but not
    /// `Allergiesprechstunde`. If empty, the type Doctolib suggests is used.
    #[serde(alias = "reasons")]
    pub appointment_types: Vec<String>,
    /// Only appointments that accept this insurance.
    pub insurance: Option<Insurance>,
    /// Only appointments that new patients can book.
    pub new_patient: bool,
    /// Only appointments that a patient of this age can book.
    pub age: Option<Age>,
    /// Only appointments at times that suit the user. Searches [`HOURS_DAYS`]
    /// days unless the query specifies a number.
    pub hours: Hours,
}

/// A practitioner's first available slot.
enum First {
    Time(Free),
    /// Nothing available.
    Nothing,
    /// The practitioner doesn't offer a matching appointment type.
    Excluded,
}

/// The current time plus this many days.
fn soon(days: u32) -> Timestamp {
    Timestamp::now() + Duration::from_hours(24 * u64::from(days))
}

/// Whether `name` contains `text` as whole words.
fn has_words(name: &str, text: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(|c: char| !c.is_alphanumeric());
        let words = words.filter(|word| !word.is_empty());
        words.map(str::to_lowercase).collect()
    };
    let (name, text) = (words(name), words(text));
    !text.is_empty() && name.windows(text.len()).any(|part| part == text)
}

/// Whether an appointment type accepts this insurance. If the profile doesn't
/// say, the search result may still reveal a private practice.
fn covers(result: &SearchResult, kind: &AppointmentType, insurance: Option<Insurance>) -> bool {
    let sector = result.sector.as_deref().unwrap_or_default();
    let private = kind.insurances.is_empty() && sector.to_lowercase().starts_with("nur_privat");
    match insurance {
        Some(Insurance::Public) if private => false,
        Some(insurance) => insured(kind, insurance),
        None => true,
    }
}

/// Whether two results are the same practitioner at the same practice. Without
/// a URL, the appointment type and its calendars decide.
fn same(a: &SearchResult, b: &SearchResult) -> bool {
    let known = a.url.is_some() || a.appointment_type == b.appointment_type;
    known && (&a.url, a.practice_id) == (&b.url, b.practice_id)
}

impl Client {
    /// Finds the earliest available appointments from today or `from`, sorted
    /// by time. Checks up to `limit` practitioners.
    ///
    /// Practitioners with availability in the next few days are checked first,
    /// unless the query or `from` rules that out. Filtering by insurance, age
    /// or new patients takes one more request for each practitioner with a
    /// slot. When filtering by appointment type, practitioners are checked in
    /// search order.
    pub async fn earliest(
        &self,
        query: &SearchQuery,
        limit: usize,
        from: Option<Date>,
        wanted: &Wanted,
    ) -> Result<Earliest, Error> {
        self.check_insurance(wanted.insurance)?;
        if !(1..=MAX_LIMIT).contains(&limit) {
            let message = tr!(
                en: "the number of practitioners must be between 1 and {MAX_LIMIT}",
                de: "Die Anzahl der Behandler muss zwischen 1 und {MAX_LIMIT} liegen",
                fr: "le nombre de praticiens doit être compris entre 1 et {MAX_LIMIT}",
                it: "il numero di professionisti deve essere compreso tra 1 e {MAX_LIMIT}",
            );
            return Err(Error::InvalidInput(message));
        }
        wanted.hours.check()?;
        let today = self.today();
        let from = from.unwrap_or(today);
        // Doctolib's search only knows about availability for the appointment
        // type it suggests.
        let own = !wanted.appointment_types.is_empty();
        check_within(query.within)?;
        // Nor does it know about hours.
        let hours = !wanted.hours.any();
        let end = query.within.filter(|_| own || hours).map(soon);
        // The search period ends at the current time of day, so include one
        // more day.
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
        let candidates = self.candidates(query, limit, windows).await?;

        let checked = candidates.practitioners.len();
        let distances = candidates
            .practitioners
            .iter()
            .filter_map(|one| one.distance);
        let reach = distances.reduce(f64::max).filter(|_| !candidates.complete);
        let mut found = Vec::new();
        let mut excluded = 0;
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
                        on_request: free.request,
                        practitioner,
                    },
                )),
                First::Nothing => {}
                First::Excluded => excluded += 1,
            }
        }
        found.retain(|(instant, _)| end.is_none_or(|end| *instant <= end));
        found.sort_by_key(|(instant, _)| *instant);
        // A slot may have been taken since the search, so someone from a later
        // window could now have the earliest one.
        let confirmed = candidates.first.is_none_or(|days| {
            let first = found.first();
            first.is_some_and(|(instant, _)| *instant <= soon(days)) || hours
        });
        Ok(Earliest {
            specialty: candidates.specialty,
            location: candidates.location,
            checked,
            total: candidates.total,
            within: candidates.within,
            gender: query.gender,
            radius: query.radius,
            insurance: wanted.insurance,
            new_patient: wanted.new_patient,
            age: wanted.age.map(Age::text),
            appointment_types: wanted.appointment_types.clone(),
            hours: hours.then(|| wanted.hours.clone()),
            until: hours.then(|| look.until.saturating_sub(jiff::Span::new().days(1))),
            reach,
            excluded,
            blocked: candidates.blocked,
            complete: candidates.complete && confirmed,
            appointments: found.into_iter().map(|(_, found)| found).collect(),
        })
    }

    /// Collects practitioners window by window until there are `limit` of
    /// them.
    async fn candidates(
        &self,
        query: &SearchQuery,
        limit: usize,
        windows: &[Option<u32>],
    ) -> Result<Candidates, Error> {
        let mut query = SearchQuery {
            within: windows[0],
            page: 1,
            ..query.clone()
        };
        let mut page = self.search_anyone(&query).await?;
        let (specialty, location) = (page.specialty.clone(), page.location.clone());
        let (mut practitioners, mut blocked) = (Vec::new(), HashSet::new());
        let mut first = None;
        let mut windows = windows[1..].iter();
        loop {
            let total = page.total;
            let found = (&mut practitioners, &mut blocked);
            let all = self.collect(page, &mut query, limit, found).await?;
            // The earliest appointment is in the first window that has any.
            if first.is_none() && !(all && practitioners.is_empty()) {
                first = Some((query.within, all && practitioners.len() <= limit));
            }
            let next = windows.next().filter(|_| practitioners.len() < limit);
            let Some(next) = next else {
                practitioners.truncate(limit);
                let (first, complete) = first.unwrap_or((None, true));
                return Ok(Candidates {
                    specialty,
                    location,
                    practitioners,
                    blocked: blocked.len(),
                    total,
                    within: query.within,
                    first,
                    complete,
                });
            };
            // Repeat the search without resolving its terms again.
            query.within = *next;
            query.page = 1;
            page = self.search_keyword(&specialty, &location, &query).await?;
        }
    }

    /// Adds practitioners from `page` and the pages after it until there are
    /// `limit` of them, and records the URLs of blocked ones. Returns whether
    /// all pages were read.
    async fn collect(
        &self,
        mut page: Search,
        query: &mut SearchQuery,
        limit: usize,
        (practitioners, blocked): (&mut Vec<SearchResult>, &mut HashSet<Option<String>>),
    ) -> Result<bool, Error> {
        let mut read = 0;
        loop {
            let count = page.results.len() as u64;
            read += count;
            let beyond = count > 0 && query.beyond(&page.results);
            for result in page.results {
                // Later windows include practitioners from earlier ones.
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
            if all || count == 0 || practitioners.len() >= limit {
                return Ok(all);
            }
            query.page += 1;
            let (specialty, location) = (page.specialty, page.location);
            page = self.search_keyword(&specialty, &location, query).await?;
        }
    }

    /// Calendars from a search result that this patient can book, or `None` if
    /// there aren't any. Only the profile has this information, so calendars
    /// it doesn't confirm are left out.
    async fn open(
        &self,
        result: &SearchResult,
        wanted: &Wanted,
    ) -> Result<Option<Vec<u64>>, Error> {
        let (Some(url), Some(matched)) = (&result.url, &result.appointment_type) else {
            return Ok(None);
        };
        let profile = match self.profile(url).await {
            Err(Error::NotFound(_) | Error::Gone(_)) => return Ok(None),
            profile => profile?,
        };
        let mut kinds = profile.appointment_types.iter();
        let kind =
            kinds.find(|kind| kind.id == matched.id && covers(result, kind, wanted.insurance));
        Ok(kind.and_then(|kind| {
            let open = kind.calendars(wanted.insurance, wanted.new_patient, wanted.age);
            let closed = |id: &u64| kind.agenda_ids.contains(id) && !open.contains(id);
            let mut calendars = matched.agenda_ids.clone();
            calendars.retain(|id| !closed(id));
            (!open.is_empty() && !calendars.is_empty()).then_some(calendars)
        }))
    }

    /// First slot for the appointment type Doctolib suggested.
    async fn first_picked(
        &self,
        practitioner: &SearchResult,
        look: &Look,
        wanted: &Wanted,
    ) -> Result<First, Error> {
        let Some(kind) = &practitioner.appointment_type else {
            return Ok(First::Nothing);
        };
        let insurance = wanted.insurance;
        let mut calendars = Calendars {
            kind: kind.id,
            agendas: &kind.agenda_ids,
            practices: practitioner.practice_id.as_slice(),
            insurance,
            // Finding out would mean another request for the profile.
            on_request: false,
        };
        let Some(time) = self.first(&calendars, look, &wanted.hours).await? else {
            return Ok(First::Nothing);
        };
        if insurance.is_none() && !wanted.new_patient && wanted.age.is_none() {
            return Ok(First::Time(time));
        }
        let open = self.open(practitioner, wanted).await?;
        let time = match &open {
            None => None,
            Some(open) if open.len() == kind.agenda_ids.len() => Some(time),
            // This slot may be in a calendar the patient can't book.
            Some(open) => {
                calendars.agendas = open;
                self.first(&calendars, look, &wanted.hours).await?
            }
        };
        Ok(time.map_or(First::Excluded, First::Time))
    }

    /// First slot for the requested appointment types. Stores the matching
    /// type in the result.
    async fn first_of(
        &self,
        practitioner: &mut SearchResult,
        look: &Look,
        wanted: &Wanted,
    ) -> Result<First, Error> {
        let Some(url) = &practitioner.url else {
            return Ok(First::Excluded);
        };
        let profile = match self.profile(url).await {
            Err(Error::NotFound(_) | Error::Gone(_)) => return Ok(First::Excluded),
            profile => profile?,
        };
        let practice = practitioner.practice_id;
        let open = |kind: &AppointmentType| {
            kind.calendars(wanted.insurance, wanted.new_patient, wanted.age)
        };
        let fits = |kind: &AppointmentType| {
            let named = wanted
                .appointment_types
                .iter()
                .any(|text| has_words(&kind.name, text));
            named
                && covers(practitioner, kind, wanted.insurance)
                && practice.is_none_or(|id| kind.practice_ids.contains(&id))
                && !open(kind).is_empty()
        };
        let mut kinds = profile.appointment_types;
        kinds.retain(fits);
        let nothing = if kinds.is_empty() {
            First::Excluded
        } else {
            First::Nothing
        };
        let mut found = Vec::new();
        for kind in kinds {
            let agendas = open(&kind);
            let practices = practice.map_or(kind.practice_ids, |id| vec![id]);
            let calendars = Calendars {
                kind: kind.id,
                agendas: &agendas,
                practices: &practices,
                insurance: wanted.insurance,
                on_request: profile.on_request,
            };
            if let Some(time) = self.first(&calendars, look, &wanted.hours).await? {
                let kind = MatchedType {
                    id: kind.id,
                    name: kind.name,
                    new_patients: None,
                    price: kind.price,
                    agenda_ids: agendas,
                };
                found.push((instant(&time.time)?, time, kind));
            }
        }
        let first = found
            .into_iter()
            .min_by_key(|(instant, free, _)| (free.request, *instant));
        Ok(first.map_or(nothing, |(_, time, kind)| {
            practitioner.appointment_type = Some(kind);
            First::Time(time)
        }))
    }
}
