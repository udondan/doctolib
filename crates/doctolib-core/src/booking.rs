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

use jiff::civil::{Date, date};
use jiff::{Timestamp, Unit};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

pub use self::cancel::CANCEL_REASONS;
use self::form::{Patient, blank, complete_address, confirmation, is_request, notices, obstacle};
use crate::account::{Account, Session};
use crate::http::Reply;
use crate::model;
use crate::model::{
    Address, AppointmentType, Appointments, BookingPlan, OwnAppointment, ProfileDetails, TypeName,
};
use crate::slots::{choose, instant, insured, practice_in};
use crate::{Client, Country, Error, Insurance, SlotsQuery, iso, tr};

const DRAFT: &str = "/online_booking/draft.json";
const PATIENTS: &str = "/account/master_patients.json";
const SELECT: &str = "/online_booking/api/slot_selection_funnel/v1/select_slot";
const FORM: &str = "/online_booking/api/checkout/v1/patient_form";
const CONFIRM: &str = "/online_booking/api/checkout/v1/patient_confirm";
/// Sends the request if the practice has to approve the appointment.
const REQUEST: &str = "/online_booking/api/appointment_request/v1/confirm";
/// Page where the user can add documents before sending the request.
const REQUEST_PAGE: &str = "/online_booking/draft/appointment_request_document";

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
    let names = names.join(", ");
    let message = tr!(
        en: "choose one of the people in your account: {names}",
        de: "Wählen Sie eine der Personen in Ihrem Konto: {names}",
        fr: "choisissez l'une des personnes de votre compte : {names}",
        it: "scegli una delle persone del tuo account: {names}",
    );
    Err(Error::InvalidInput(message))
}

/// Whether the response confirms that there is no draft. An error doesn't.
fn no_draft(reply: &Reply) -> bool {
    reply.missing || (reply.success && blank(&reply.body))
}

/// Finds the entry in `times` that matches `start`, exactly or to the minute.
fn choose_time(times: &[String], start: &str) -> Option<String> {
    let start = iso(start).replace(' ', "T");
    let minute = start.len() == "2027-01-31T09:00".len();
    let is = |time: &&String| **time == start || (minute && time.starts_with(&start));
    times.iter().find(is).cloned()
}

/// Whether Doctolib only waits for the request to be sent.
fn ready_to_request(reply: &Reply) -> bool {
    let page = reply.body["redirection"].as_str();
    reply.success && page.is_some_and(|page| page.contains(REQUEST_PAGE))
}

/// The insurance that decides which calendars can be booked. Outside Germany,
/// patients don't choose one, so it's only known if the appointment type
/// accepts a single one.
fn insurance_for(
    country: Country,
    kind: &AppointmentType,
    person: &Person,
    order: &Order,
) -> Result<Option<Insurance>, String> {
    if country == Country::Germany {
        return Ok(person.insurance(order));
    }
    match &kind.insurances[..] {
        [] => Ok(None),
        [only] => Ok(Insurance::from_name(only)),
        _ => Err(tr!(
            en: "you have to choose between public and private care",
            de: "Sie müssen zwischen gesetzlicher und privater Behandlung wählen",
            fr: "vous devez choisir entre le secteur public et le secteur privé",
            it: "devi scegliere tra servizio sanitario nazionale e visita privata",
        )),
    }
}

/// A slot that matches an order.
struct Offer {
    time: String,
    practice: u64,
    substitute: Option<String>,
    /// Whether the practice has to approve it.
    on_request: bool,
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

fn website(why: String, url: &str) -> Error {
    Error::NeedsWebsite {
        reason: why,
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
    ) -> Result<Offer, Error> {
        let practices = practice.map_or_else(|| kind.practice_ids.clone(), |id| vec![id]);
        let (mut found, mut candidates) = (Vec::new(), Vec::new());
        for practice in practices {
            let free = self.free(profile, kind, query, Some(practice));
            let free = free.await?;
            let slot = choose_time(&free.slots, start);
            let on_request = slot.is_none();
            let time = slot.or_else(|| choose_time(&free.requests, start));
            found.extend(time.map(|time| {
                let mut others = free.substitutes.iter();
                let other = others.find(|other| other.slots.contains(&time));
                Offer {
                    substitute: other.map(|other| other.name.clone()),
                    time,
                    practice,
                    on_request,
                }
            }));
            candidates.extend(free.slots);
        }
        // Prefer a practice where the slot can be booked right away.
        if found.iter().any(|offer| !offer.on_request) {
            found.retain(|offer| !offer.on_request);
        }
        if let [_, second, ..] = &found[..] {
            let second = second.practice;
            let message = tr!(
                en: "this profile has that slot at several practices: add the one you want to the URL, e.g. ?pid=practice-{second}",
                de: "Dieses Profil bietet den Termin in mehreren Praxen an. Ergänzen Sie die gewünschte in der URL, z. B. ?pid=practice-{second}",
                fr: "ce profil propose ce créneau dans plusieurs cabinets : ajoutez celui de votre choix à l'URL, p. ex. ?pid=practice-{second}",
                it: "questo profilo offre l'orario in più studi: aggiungi all'URL quello che preferisci, ad es. ?pid=practice-{second}",
            );
            return Err(Error::InvalidInput(message));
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
    #[expect(clippy::too_many_lines, reason = "each message has four lines")]
    pub async fn reserve(&self, client: &Client, order: &Order) -> Result<Reservation, Error> {
        let elsewhere = |country| country != self.country;
        if elsewhere(client.country) || Country::of_url(&order.url).is_some_and(elsewhere) {
            let message = tr!(
                en: "this profile is on another country's Doctolib site",
                de: "Dieses Profil gehört zur Doctolib-Website eines anderen Landes",
                fr: "ce profil se trouve sur le site Doctolib d'un autre pays",
                it: "questo profilo si trova sul sito Doctolib di un altro paese",
            );
            return Err(Error::InvalidInput(message));
        }
        client.check_insurance(order.insurance)?;
        let start = iso(&order.start);
        let day = start.get(..10).and_then(|day| day.parse().ok());
        let day = day.ok_or_else(|| {
            let (start, example) = (&order.start, crate::day(date(2027, 1, 31)));
            Error::InvalidInput(tr!(
                en: "{start:?} is not a time like {example} 09:00",
                de: "{start:?} ist keine Zeitangabe wie {example} 09:00",
                fr: "{start:?} n'est pas une date et une heure comme {example} 09:00",
                it: "{start:?} non è una data con orario come {example} 09:00",
            ))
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
        let Offer {
            time,
            practice,
            substitute,
            on_request,
        } = free.await?;
        let start = instant(&time)?;

        let mut session = self.ready().await?;
        if self.find(start).await?.is_some() {
            let message = tr!(
                en: "you already have an appointment at that time",
                de: "Sie haben zu dieser Zeit bereits einen Termin",
                fr: "vous avez déjà un rendez-vous à cette heure-là",
                it: "hai già un appuntamento a quell'ora",
            );
            return Err(Error::InvalidInput(message));
        }
        let people = self.persons().await?;
        let person = choose_person(&people, order.person.as_deref())?;
        let held = self.exchange(&mut session, Method::GET, DRAFT, &[], None);
        if !no_draft(&held.await?) {
            let why = tr!(
                en: "you have another unfinished booking",
                de: "Sie haben noch eine andere Buchung nicht abgeschlossen",
                fr: "vous avez une autre réservation en cours",
                it: "hai un'altra prenotazione non completata",
            );
            return Err(website(why, &profile.url));
        }

        let insurance = insurance_for(self.country, kind, person, order);
        let insurance = insurance.map_err(|why| website(why, &profile.url))?;
        // The account may list a different insurance than the search used.
        let agendas = kind.calendars(insurance, !order.existing_patient, None);
        if agendas.is_empty() || insurance.is_some_and(|own| !insured(kind, own)) {
            let message = tr!(
                en: "this appointment type isn't available with the insurance in your account",
                de: "Diese Terminart gibt es nicht für die Versicherung in Ihrem Konto",
                fr: "ce motif de consultation n'est pas proposé avec l'assurance indiquée dans votre compte",
                it: "questa prestazione non è disponibile con l'assicurazione indicata nel tuo account",
            );
            return Err(Error::InvalidInput(message));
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
        let body = confirmation(&form, !order.existing_patient, self.country);
        // If either says so, the user has to know that it's only a request.
        let on_request = on_request || is_request(&form);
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
                on_request,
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
            let why = tr!(
                en: "Doctolib didn't reserve the slot",
                de: "Doctolib hat den Termin nicht reserviert",
                fr: "Doctolib n'a pas réservé le créneau",
                it: "Doctolib non ha riservato l'orario",
            );
            return Err(website(why, url));
        }
        let zone = self.country.time_zone();
        let today = zone.to_datetime(Timestamp::now()).date();
        let rules = notices(&reply.body["draft_rules"], patient, today);
        let rules = rules.map_err(|why| website(why, url))?;
        let query = [("master_patient_uuid", person.uuid.clone())];
        let form = self.exchange(session, Method::GET, FORM, &query, None);
        let mut form = form.await?;
        if let Some(why) = obstacle(&form.body, self.country) {
            return Err(website(why, url));
        }
        // Never book for anyone other than the patient in the plan.
        if form.body["patient"]["uuid"] != *person.uuid {
            let why = tr!(
                en: "Doctolib selected a different patient",
                de: "Doctolib hat eine andere Person ausgewählt",
                fr: "Doctolib a sélectionné un autre patient",
                it: "Doctolib ha selezionato un altro paziente",
            );
            return Err(website(why, url));
        }
        let address = complete_address(&mut form.body, patient.address.as_ref())?;
        Ok((rules, form.body, address))
    }

    /// Books the appointment, or requests it if the practice has to approve it.
    /// Each step is sent exactly once.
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
            let message = tr!(
                en: "another slot has been reserved in the meantime",
                de: "Inzwischen wurde ein anderer Termin reserviert",
                fr: "un autre créneau a été réservé entre-temps",
                it: "nel frattempo è stato riservato un altro orario",
            );
            return Err(Error::InvalidInput(message));
        }
        if !session.fresh() || session.held.is_none() {
            drop(session);
            self.release().await?;
            let message = tr!(
                en: "the reservation has expired, please book again",
                de: "Die Reservierung ist abgelaufen, bitte buchen Sie erneut",
                fr: "la réservation du créneau a expiré, veuillez recommencer",
                it: "la prenotazione temporanea è scaduta, ripeti la prenotazione",
            );
            return Err(Error::InvalidInput(message));
        }
        let sent = self.exchange(&mut session, Method::POST, CONFIRM, &[], Some(&body));
        let mut sent = sent.await;
        if plan.on_request && sent.as_ref().is_ok_and(ready_to_request) {
            let request = self.exchange(&mut session, Method::POST, REQUEST, &[], None);
            sent = request.await;
        }
        let sent = match unless_unsent(sent) {
            Ok(sent) => sent,
            Err(error) => return Err(self.give_up(&mut session, error).await),
        };
        let refusal = match sent {
            Some(reply) if !reply.success => tr!(
                en: "Doctolib rejected the booking",
                de: "Doctolib hat die Buchung abgelehnt",
                fr: "Doctolib a refusé la réservation",
                it: "Doctolib ha rifiutato la prenotazione",
            ),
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
                tr!(
                    en: "Doctolib asks for another step",
                    de: "Doctolib verlangt einen weiteren Schritt",
                    fr: "Doctolib demande une étape supplémentaire",
                    it: "Doctolib richiede un altro passaggio",
                )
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
            reason: tr!(
                en: "nothing was booked",
                de: "Es wurde nichts gebucht",
                fr: "aucun rendez-vous n'a été pris",
                it: "non è stato prenotato nulla",
            ),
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
        assert!(found("20.01.2099 09:00") && found("20/01/2099 09:00"));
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
