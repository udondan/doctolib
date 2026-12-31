//! Available appointments, for one profile or the earliest at a location.

mod earliest;

use std::collections::HashSet;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::Value;

pub use earliest::Wanted;

use crate::lookup::full_name;
use crate::model::{AppointmentType, ProfileDetails, Slots, Substitute, TypeName};
use crate::{Age, Client, Country, Error, Hours, tr};

const PATH: &str = "/availabilities.json";

/// Maximum number of days to list, roughly how far ahead Doctolib accepts
/// bookings.
pub const MAX_DAYS: u32 = 180;
/// Maximum number of days per request.
const WINDOW: u32 = 15;
/// Minimum number of days Doctolib accepts.
const MIN_DAYS: u32 = 2;

/// The patient's type of health insurance.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Insurance {
    Public,
    Private,
}

impl Insurance {
    /// Name in the current language.
    pub fn label(self) -> String {
        match self {
            Self::Public => tr!(en: "public", de: "gesetzlich", fr: "publique", it: "pubblica"),
            Self::Private => tr!(en: "private", de: "privat", fr: "privée", it: "privata"),
        }
    }

    /// Doctolib's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }

    /// Looks up an insurance type by name.
    pub fn from_name(name: &str) -> Option<Self> {
        let all = [Self::Public, Self::Private];
        all.into_iter().find(|insurance| insurance.name() == name)
    }
}

/// Which available appointments of a profile to list.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct SlotsQuery {
    /// Profile URL. If it contains a `pid`, as in search results, only
    /// appointments at that practice are listed.
    pub url: String,
    /// Appointment type: its ID or part of its name. Optional if the profile
    /// has only one.
    #[serde(alias = "reason")]
    pub appointment_type: Option<String>,
    pub insurance: Option<Insurance>,
    /// Only appointments that new patients can book.
    pub new_patient: bool,
    /// Only appointments that a patient of this age can book.
    pub age: Option<Age>,
    /// First day. Defaults to today.
    pub from: Option<Date>,
    /// Only appointments at times that suit the user.
    pub hours: Hours,
    /// Number of days, up to [`MAX_DAYS`]. Takes one request per 15 days.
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
    /// Substitutes and the start times they cover.
    substitution: Option<Value>,
    /// Start times that the practice has to confirm.
    appointment_request_slots: Option<Vec<Slot>>,
}

/// An available slot.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Free {
    time: String,
    /// Substitute covering for the practitioner.
    substitute: Option<String>,
    /// Whether the practice has to confirm it.
    request: bool,
}

impl Day {
    /// All slots of the day, including those that can only be requested.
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
        let times = |slots: Vec<Slot>| slots.into_iter().map(Slot::time).collect::<Vec<_>>();
        let requests = times(self.appointment_request_slots.unwrap_or_default());
        let mut all = times(self.slots);
        // The website expects slots on request to be among the others too.
        all.extend(requests.iter().cloned());
        let mut seen = HashSet::new();
        all.retain(|time| seen.insert(time.clone()));
        let free = all.into_iter().map(|time| Free {
            substitute: substitute(&time),
            request: requests.contains(&time),
            time,
        });
        free.collect()
    }
}

/// Available slots within a period.
struct Window {
    free: Vec<Free>,
    /// First bookable slot after this period, if known.
    next: Option<String>,
    /// True if nothing is available because the practice hasn't opened these
    /// days yet.
    not_yet_open: bool,
}

/// A slot, given either as a start time or as an object containing one.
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

/// The calendars to query for an appointment type.
struct Calendars<'a> {
    kind: u64,
    agendas: &'a [u64],
    practices: &'a [u64],
    insurance: Option<Insurance>,
    /// Whether some slots may only be available on request. Doctolib leaves
    /// those out when it reports the next available one.
    on_request: bool,
}

/// Formats IDs the way Doctolib expects them.
fn numbers(ids: &[u64]) -> String {
    let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
    ids.join("-")
}

/// Finds the appointment types matching `query`: an exact match by ID or name,
/// otherwise every type whose name contains it.
fn fitting<'a>(kinds: &[&'a AppointmentType], query: &str) -> Vec<&'a AppointmentType> {
    let query = query.trim().to_lowercase();
    let exact = |kind: &&&AppointmentType| {
        kind.id.to_string() == query || kind.name.to_lowercase() == query
    };
    let exact: Vec<_> = kinds.iter().filter(exact).copied().collect();
    if !exact.is_empty() {
        return exact;
    }
    let part = |kind: &&&AppointmentType| kind.name.to_lowercase().contains(&query);
    kinds.iter().filter(part).copied().collect()
}

/// Picks the one appointment type that matches the query.
pub(crate) fn choose<'a>(
    profile: &'a ProfileDetails,
    query: &SlotsQuery,
    practice: Option<u64>,
) -> Result<&'a AppointmentType, Error> {
    let bookable = |kind: &&AppointmentType| {
        let insured = query
            .insurance
            .is_none_or(|insurance| insured(kind, insurance));
        let open = !kind
            .calendars(query.insurance, query.new_patient, query.age)
            .is_empty();
        insured && open && practice.is_none_or(|id| kind.practice_ids.contains(&id))
    };
    let all: Vec<&AppointmentType> = profile.appointment_types.iter().filter(bookable).collect();
    let text = query.appointment_type.as_deref().unwrap_or_default();
    let found = if text.trim().is_empty() {
        all.clone()
    } else {
        fitting(&all, text)
    };
    let names = |kinds: &[&AppointmentType]| {
        let names = kinds.iter().map(|r| format!("{} {}", r.id, r.name));
        names.collect()
    };
    match &found[..] {
        [kind] => Ok(kind),
        [] => Err(Error::UnknownType {
            candidates: names(&all),
        }),
        several => Err(Error::AmbiguousType {
            candidates: names(several),
        }),
    }
}

/// Parses a start time so that it can be compared.
pub(crate) fn instant(time: &str) -> Result<Timestamp, Error> {
    time.parse().map_err(|_| Error::UnexpectedAnswer {
        path: PATH.to_owned(),
        reason: tr!(
            en: "invalid start time",
            de: "ungültige Anfangszeit",
            fr: "heure de début incorrecte",
            it: "ora di inizio non valida",
        ),
    })
}

/// The date of an appointment in the practice's local time.
fn day_of(time: &str) -> Option<Date> {
    time.get(..10)?.parse().ok()
}

/// Extracts the practice ID from a search result's URL.
pub(crate) fn practice_in(url: &str) -> Option<u64> {
    let (_, id) = url.split_once("pid=practice-")?;
    let end = id.find(|c: char| !c.is_ascii_digit()).unwrap_or(id.len());
    id[..end].parse().ok()
}

/// Whether an appointment type accepts an insurance.
pub(crate) fn insured(kind: &AppointmentType, insurance: Insurance) -> bool {
    kind.insurances.is_empty() || kind.insurances.iter().any(|i| i == insurance.name())
}

impl Client {
    /// Only Germany distinguishes between insurance types.
    pub(crate) fn check_insurance(&self, insurance: Option<Insurance>) -> Result<(), Error> {
        if insurance.is_some() && self.country != Country::Germany {
            let message = tr!(
                en: "filtering by insurance is only possible in Germany",
                de: "Nach Versicherung lässt sich nur in Deutschland filtern",
                fr: "le filtre par type d'assurance n'existe que pour l'Allemagne",
                it: "è possibile filtrare per assicurazione solo in Germania",
            );
            return Err(Error::InvalidInput(message));
        }
        Ok(())
    }

    /// Today's date in the practice's time zone.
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
            ("visit_motive_ids", calendars.kind.to_string()),
            ("agenda_ids", numbers(calendars.agendas)),
            ("practice_ids", numbers(calendars.practices)),
            ("limit", days.max(MIN_DAYS).to_string()),
        ];
        if let Some(insurance) = calendars.insurance {
            query.push(("insurance_sector", insurance.name().to_owned()));
        }
        self.doctolib.get(PATH, &query).await
    }

    /// Lists a profile's available appointments.
    pub async fn slots(&self, query: &SlotsQuery) -> Result<Slots, Error> {
        if !(1..=MAX_DAYS).contains(&query.days) {
            let message = tr!(
                en: "the number of days must be between 1 and {MAX_DAYS}",
                de: "Die Anzahl der Tage muss zwischen 1 und {MAX_DAYS} liegen",
                fr: "le nombre de jours doit être compris entre 1 et {MAX_DAYS}",
                it: "il numero di giorni deve essere compreso tra 1 e {MAX_DAYS}",
            );
            return Err(Error::InvalidInput(message));
        }
        self.check_insurance(query.insurance)?;
        query.hours.check()?;
        let profile = self.profile(&query.url).await?;
        let practice = practice_in(&query.url);
        let kind = choose(&profile, query, practice)?;
        self.free(&profile, kind, query, practice).await
    }

    /// Lists available appointments of one type, at one practice or all of
    /// them.
    pub(crate) async fn free(
        &self,
        profile: &ProfileDetails,
        kind: &AppointmentType,
        query: &SlotsQuery,
        practice: Option<u64>,
    ) -> Result<Slots, Error> {
        let calendars = Calendars {
            kind: kind.id,
            agendas: &kind.calendars(query.insurance, query.new_patient, query.age),
            practices: match &practice {
                Some(practice) => std::slice::from_ref(practice),
                None => &kind.practice_ids,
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
            appointment_type: TypeName {
                id: kind.id,
                name: kind.name.clone(),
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

    /// Fetches the available slots of a period, in as few requests as
    /// possible.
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
            // When asked for a single day, Doctolib also returns the next one.
            let mut later = found.flat_map(Day::free).filter(|free| !free.request);
            let later = later.next().map(|free| free.time);
            let next = later.or(answer.next_slot);
            let closed = answer.reason.as_deref() == Some("not_opened_availability");

            start = start.saturating_add(jiff::Span::new().days(left));
            if free.len() == before && !calendars.on_request {
                // There is nothing before the next slot, so skip ahead.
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
