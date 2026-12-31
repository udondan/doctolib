//! Books and cancels appointments.
//!
//! Doctolib books in several steps: it holds the slot as a draft, asks for
//! whatever the practice wants to know and books once the draft is confirmed.
//! This module never guesses an answer. If a question needs one, the draft is
//! released and the user is sent to the website. A confirmation is never sent
//! twice; the list of appointments shows whether it worked.

mod cancel;
mod form;

use std::sync::atomic::{AtomicU64, Ordering};

use jiff::civil::Date;
use jiff::{Timestamp, Unit};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

pub use self::cancel::CANCEL_REASONS;
use self::form::{Patient, blank, complete_address, confirmation, notices, obstacle};
use crate::account::{Account, Session};
use crate::http::Reply;
use crate::model;
use crate::model::{
    Address, AppointmentType, Appointments, BookingPlan, OwnAppointment, ProfileDetails, TypeName,
};
use crate::slots::{choose, instant, insured, practice_in};
use crate::{Client, Country, Error, Insurance, SlotsQuery};

const DRAFT: &str = "/online_booking/draft.json";
const PATIENTS: &str = "/account/master_patients.json";
const SELECT: &str = "/online_booking/api/slot_selection_funnel/v1/select_slot";
const FORM: &str = "/online_booking/api/checkout/v1/patient_form";
const CONFIRM: &str = "/online_booking/api/checkout/v1/patient_confirm";

/// ID for the next reservation, unique across accounts.
static RESERVATIONS: AtomicU64 = AtomicU64::new(0);

/// How many times to look for a new appointment, which may take a moment to
/// appear.
const LOOKS: usize = 3;

/// An appointment to book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Order {
    /// Profile URL, as returned in search results.
    pub url: String,
    /// Start time as listed by `slots`, or in the form `2027-01-31 09:00`.
    pub start: String,
    /// Appointment type: its ID or part of its name. Optional if the profile
    /// has only one.
    pub appointment_type: Option<String>,
    pub insurance: Option<Insurance>,
    /// Whether the patient has been to the practice before.
    pub existing_patient: bool,
    /// Name of the patient. Defaults to the account holder.
    pub person: Option<String>,
    /// The patient's address. Only used if the practice requires one and the
    /// account doesn't have it.
    pub address: Option<Address>,
}

/// A slot that Doctolib is holding for the user for a few minutes.
#[derive(Debug)]
pub struct Reservation {
    pub plan: BookingPlan,
    number: u64,
    start: Timestamp,
    /// Request body that confirms the booking. Contains personal data.
    body: Value,
}

#[derive(Deserialize)]
pub(crate) struct Person {
    uuid: String,
    kind: Option<String>,
    first_name: Option<String>,
    last_name: Option<String>,
    birthdate: Option<String>,
    insurance_sector: Option<String>,
}

impl Person {
    /// Returns only what's needed to choose this person when booking.
    pub(crate) fn shown(&self, today: Date) -> model::Person {
        let born = self.birthdate.as_deref();
        let born: Option<Date> = born.and_then(|born| born.get(..10)?.parse().ok());
        let age = born.and_then(|born| born.until((Unit::Year, today)).ok());
        model::Person {
            name: self.name(),
            account_holder: self.kind.as_deref() == Some("main"),
            insurance: self
                .insurance_sector
                .as_deref()
                .and_then(Insurance::from_name),
            age: age.and_then(|age| u32::try_from(age.get_years()).ok()),
        }
    }

    /// The insurance from the order, or the one saved in the account.
    fn insurance(&self, order: &Order) -> Option<Insurance> {
        let own = self.insurance_sector.as_deref();
        order
            .insurance
            .or_else(|| own.and_then(Insurance::from_name))
    }

    fn name(&self) -> String {
        crate::lookup::full_name(&[self.first_name.clone(), self.last_name.clone()])
    }

    /// Whether `name` matches the first name or the full name.
    fn is(&self, name: &str) -> bool {
        let same = |own: &str| own.to_lowercase() == name.trim().to_lowercase();
        self.first_name.as_deref().is_some_and(same) || same(&self.name())
    }
}

/// Finds the person with that name. Defaults to the account holder.
fn choose_person<'a>(people: &'a [Person], name: Option<&str>) -> Result<&'a Person, Error> {
    let fits = |person: &&Person| match name {
        Some(name) => person.is(name),
        None => person.kind.as_deref() == Some("main"),
    };
    let found: Vec<_> = people.iter().filter(fits).collect();
    if let [person] = found[..] {
        return Ok(person);
    }
    let names: Vec<_> = people.iter().map(Person::name).collect();
    let message = format!(
        "choose one of the people in your account: {}",
        names.join(", ")
    );
    Err(Error::InvalidInput(message))
}

/// Whether the response confirms that there is no draft. An error doesn't.
fn no_draft(reply: &Reply) -> bool {
    reply.missing || (reply.success && blank(&reply.body))
}

/// Finds the entry in `times` that matches `start`, exactly or to the minute.
fn choose_time(times: &[String], start: &str) -> Option<String> {
    let start = start.trim().replace(' ', "T");
    let minute = start.len() == "2027-01-31T09:00".len();
    let is = |time: &&String| **time == start || (minute && time.starts_with(&start));
    times.iter().find(is).cloned()
}

/// Returns `None` if the response was lost, in which case we can't know
/// whether the change went through. Fails if the request never reached
/// Doctolib.
fn unless_unsent(sent: Result<Reply, Error>) -> Result<Option<Reply>, Error> {
    match sent {
        Ok(reply) => Ok(Some(reply)),
        Err(
            error @ (Error::LoginRequired
            | Error::Blocked { .. }
            | Error::LimitReached { .. }
            | Error::State(_)),
        ) => Err(error),
        Err(_) => Ok(None),
    }
}

/// Appointments that haven't started yet.
fn coming(list: Appointments) -> impl Iterator<Item = OwnAppointment> {
    let all = list.confirmed.into_iter().chain(list.pending);
    all.filter(|own| !own.canceled)
}

fn website(why: impl Into<String>, url: &str) -> Error {
    Error::NeedsWebsite {
        reason: why.into(),
        url: url.to_owned(),
    }
}

impl Client {
    /// Finds the slot that matches `start` and the practice offering it.
    /// Queries the practices one by one, because the address depends on it.
    async fn offer(
        &self,
        profile: &ProfileDetails,
        kind: &AppointmentType,
        query: &SlotsQuery,
        practice: Option<u64>,
        start: &str,
    ) -> Result<(String, u64, Option<String>), Error> {
        let practices = practice.map_or_else(|| kind.practice_ids.clone(), |id| vec![id]);
        let (mut found, mut candidates) = (Vec::new(), Vec::new());
        let mut requested = false;
        for practice in practices {
            let free = self.free(profile, kind, query, Some(practice));
            let free = free.await?;
            requested |= choose_time(&free.requests, start).is_some();
            found.extend(choose_time(&free.slots, start).map(|time| {
                let mut others = free.substitutes.iter();
                let other = others.find(|other| other.slots.contains(&time));
                (time, practice, other.map(|other| other.name.clone()))
            }));
            candidates.extend(free.slots);
        }
        if let [_, (_, second, _), ..] = &found[..] {
            let message = format!(
                "this profile has that slot at several practices: add the one you want to the URL, \
                 e.g. ?pid=practice-{second}"
            );
            return Err(Error::InvalidInput(message));
        }
        if found.is_empty() && requested {
            let why = "the practice has to approve it first";
            return Err(website(why, &profile.url));
        }
        candidates.sort_unstable();
        candidates.dedup();
        found.pop().ok_or(Error::SlotTaken { candidates })
    }
}

impl Account {
    /// The people in the account. Requires an active session.
    pub(crate) async fn persons(&self) -> Result<Vec<Person>, Error> {
        self.http.get(PATIENTS, &[]).await
    }

    /// Sends a request that is part of a booking or cancellation.
    async fn exchange(
        &self,
        session: &mut Session,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Reply, Error> {
        if session.token.is_none() && method != Method::GET {
            session.token = self.http.token("/account/appointments").await?;
        }
        let token = session.token.take();
        let sent = self
            .http
            .exchange(method, path, query, token.as_deref(), body);
        // If the response gets lost, the token may be stale, so the next
        // request fetches a new one.
        let reply = sent.await?;
        session.token = reply.token.clone().or(token);
        Ok(reply)
    }

    /// Reserves the slot and returns what would be booked. Nothing is booked
    /// until [`Self::confirm`]; [`Self::release`] gives the slot back.
    pub async fn reserve(&self, client: &Client, order: &Order) -> Result<Reservation, Error> {
        if client.country != Country::Germany
            || Country::of_url(&order.url).is_some_and(|country| country != Country::Germany)
        {
            let message = "appointments can only be booked in Germany";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let day = order
            .start
            .trim()
            .get(..10)
            .and_then(|day| day.parse().ok());
        let day = day.ok_or_else(|| {
            let start = &order.start;
            Error::InvalidInput(format!("{start:?} is not a time like 2027-01-31 09:00"))
        })?;
        let query = SlotsQuery {
            url: order.url.clone(),
            appointment_type: order.appointment_type.clone(),
            insurance: order.insurance,
            new_patient: !order.existing_patient,
            from: Some(day),
            days: 1,
            // The practice enforces its own age limits.
            ..SlotsQuery::default()
        };
        let practice = practice_in(&order.url);
        let client = &self.reader(client).await?.client();
        // Cached profiles may be outdated.
        let profile = client.load_profile(&order.url, true).await?;
        let kind = choose(&profile, &query, practice)?;
        let free = client.offer(&profile, kind, &query, practice, &order.start);
        let (time, practice, substitute) = free.await?;
        let start = instant(&time)?;

        let mut session = self.ready().await?;
        if self.find(start).await?.is_some() {
            let message = "you already have an appointment at that time";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let people = self.persons().await?;
        let person = choose_person(&people, order.person.as_deref())?;
        let held = self.exchange(&mut session, Method::GET, DRAFT, &[], None);
        if !no_draft(&held.await?) {
            return Err(website("you have another unfinished booking", &profile.url));
        }

        let insurance = person.insurance(order);
        // The account may list a different insurance than the search used.
        let agendas = kind.calendars(insurance, !order.existing_patient, None);
        if agendas.is_empty() || insurance.is_some_and(|own| !insured(kind, own)) {
            let message =
                "this appointment type isn't available with the insurance in your account";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let body = json!({
            "source_action": "profile",
            "start_date": time,
            "profile_id": profile.id,
            "insurance_sector": insurance.map(Insurance::name),
            "visit_motive_ids": [kind.id],
            "new_patient": !order.existing_patient,
            "agenda_ids": agendas,
            "practice_ids": [practice],
            "master_patient_uuid": person.uuid,
        });
        let born = person.birthdate.as_deref();
        let patient = Patient {
            known: order.existing_patient,
            born: born.and_then(|born| born.get(..10)?.parse().ok()),
            address: order.address.clone(),
        };
        // From here on, a draft for this order may exist even if we're
        // interrupted.
        let number = RESERVATIONS.fetch_add(1, Ordering::Relaxed);
        session.held = Some(number);
        let held = self.hold(&mut session, &body, person, &patient, &profile.url);
        let (notices, form, patient_address) = match held.await {
            Ok(held) => held,
            Err(error) => return Err(self.give_up(&mut session, error).await),
        };
        let mut places = profile.practices.iter();
        let place = places.find(|place| place.ids.contains(&practice));
        let body = confirmation(&form, !order.existing_patient);
        Ok(Reservation {
            plan: BookingPlan {
                start: time,
                name: profile.name.clone(),
                address: place.map_or_else(Address::default, |place| place.address.clone()),
                appointment_type: TypeName {
                    id: kind.id,
                    name: kind.name.clone(),
                },
                patient: person.name(),
                patient_address,
                new_patient: body["draft"]["new_patient"] == true,
                insurance,
                price: kind.price,
                substitute,
                notices,
                url: profile.url.clone(),
            },
            number,
            start,
            body,
        })
    }

    /// Creates the draft and loads its form.
    async fn hold(
        &self,
        session: &mut Session,
        body: &Value,
        person: &Person,
        patient: &Patient,
        url: &str,
    ) -> Result<(Vec<String>, Value, Option<Address>), Error> {
        let reply = self.exchange(session, Method::POST, SELECT, &[], Some(body));
        let reply = reply.await?;
        let error = &reply.body["errors"][0]["error_code"];
        if error == "unavailable_slot" {
            return Err(Error::SlotTaken {
                candidates: Vec::new(),
            });
        }
        if !reply.success || !error.is_null() {
            return Err(website("Doctolib didn't reserve the slot", url));
        }
        let today = Country::Germany
            .time_zone()
            .to_datetime(Timestamp::now())
            .date();
        let rules = notices(&reply.body["draft_rules"], patient, today);
        let rules = rules.map_err(|why| website(why, url))?;
        let query = [("master_patient_uuid", person.uuid.clone())];
        let form = self.exchange(session, Method::GET, FORM, &query, None);
        let mut form = form.await?;
        if let Some(why) = obstacle(&form.body) {
            return Err(website(why, url));
        }
        // Never book for anyone other than the patient in the plan.
        if form.body["patient"]["uuid"] != *person.uuid {
            return Err(website("Doctolib selected a different patient", url));
        }
        let address = complete_address(&mut form.body, patient.address.as_ref())?;
        Ok((rules, form.body, address))
    }

    /// Books the appointment. The confirmation is sent exactly once.
    pub async fn confirm(&self, reservation: Reservation) -> Result<OwnAppointment, Error> {
        let Reservation {
            plan,
            number,
            start,
            body,
        } = reservation;
        let mut session = self.session.lock().await;
        if session.held.is_some_and(|held| held != number) {
            // Confirming now would book the newer reservation.
            let message = "another slot has been reserved in the meantime";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        if !session.fresh() || session.held.is_none() {
            drop(session);
            self.release().await?;
            let message = "the reservation has expired, please book again";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let sent = self.exchange(&mut session, Method::POST, CONFIRM, &[], Some(&body));
        let sent = match unless_unsent(sent.await) {
            Ok(sent) => sent,
            Err(error) => return Err(self.give_up(&mut session, error).await),
        };
        let refusal = match sent {
            Some(reply) if !reply.success => "Doctolib rejected the booking",
            reply => {
                if let Some(own) = self.look(start).await? {
                    session.held = None;
                    return Ok(own);
                }
                // It may still show up, unless Doctolib asks for another step.
                let step = |reply: Reply| {
                    reply.body["redirection"].is_string() && reply.body["final_step"] != true
                };
                if !reply.is_some_and(step) {
                    return Err(Error::OutcomeUnknown);
                }
                "Doctolib asks for another step"
            }
        };
        let refusal = website(refusal, &plan.url);
        Err(self.give_up(&mut session, refusal).await)
    }

    /// Looks for the new appointment, which may take a moment to appear.
    async fn look(&self, start: Timestamp) -> Result<Option<OwnAppointment>, Error> {
        for look in 0..LOOKS {
            if look > 0 {
                tokio::time::sleep(self.pause).await;
            }
            let found = self.find(start).await;
            if let Some(own) = found.map_err(|_| Error::OutcomeUnknown)? {
                return Ok(Some(own));
            }
        }
        Ok(None)
    }

    /// Releases the reserved slot. Leaves bookings alone that this instance
    /// didn't start, such as one in the user's browser.
    pub async fn release(&self) -> Result<(), Error> {
        if self.session.lock().await.held.is_none() {
            return Ok(());
        }
        let mut session = self.ready().await?;
        self.give_back(&mut session).await
    }

    /// Discards the draft after an error and returns the error. Mentions it if
    /// the draft may still exist.
    async fn give_up(&self, session: &mut Session, error: Error) -> Error {
        match self.give_back(session).await {
            Ok(()) => error,
            Err(_) => Error::NotReleased {
                reason: error.to_string(),
            },
        }
    }

    /// Discards the draft. Retries with a fresh token, because the old one may
    /// be stale after a rejected request.
    async fn give_back(&self, session: &mut Session) -> Result<(), Error> {
        for _ in 0..2 {
            let discard = self.exchange(session, Method::DELETE, DRAFT, &[], None);
            if discard.await.is_ok_and(|reply| reply.success) {
                session.held = None;
                return Ok(());
            }
            // No draft is fine too.
            let left = self.exchange(session, Method::GET, DRAFT, &[], None);
            if left.await.is_ok_and(|left| no_draft(&left)) {
                session.held = None;
                return Ok(());
            }
            session.token = None;
        }
        Err(Error::NotReleased {
            reason: "nothing was booked".to_owned(),
        })
    }

    /// Finds the user's appointment that starts at this time.
    async fn find(&self, start: Timestamp) -> Result<Option<OwnAppointment>, Error> {
        let mut all = coming(self.list().await?);
        Ok(all.find(|own| instant(&own.start).ok() == Some(start)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_complete_times_only() {
        let times = ["2099-01-20T09:00:00.000+01:00".to_owned()];
        let found = |start| choose_time(&times, start).is_some();
        assert!(found(" 2099-01-20 09:00 ") && found("2099-01-20T09:00") && found(&times[0]));
        for start in ["", "2099-01-20", "2099-01-20 09:0", "2099-01-20 09:01"] {
            assert!(!found(start), "{start}");
        }
    }

    #[test]
    fn chooses_a_person() {
        let person = |kind: &str, first: &str| Person {
            uuid: first.to_owned(),
            kind: Some(kind.to_owned()),
            first_name: Some(first.to_owned()),
            last_name: Some("Muster".to_owned()),
            birthdate: None,
            insurance_sector: None,
        };
        let people = [person("main", "Erika"), person("relative", "Mia")];
        let choose = |name| choose_person(&people, name).map(|person| &*person.uuid);
        assert_eq!(choose(None).unwrap(), "Erika");
        assert_eq!(choose(Some(" mia")).unwrap(), "Mia");
        assert_eq!(choose(Some("Mia Muster")).unwrap(), "Mia");
        let error = choose(Some("Max")).unwrap_err().to_string();
        assert!(error.ends_with("Erika Muster, Mia Muster"), "{error}");
    }
}
