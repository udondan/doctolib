//! Books and cancels appointments of the user.
//!
//! Doctolib books in steps: it holds the appointment as a draft, asks for what
//! the practice wants to know, and books when that is confirmed. Nothing here
//! guesses an answer: what needs one is left to the website, and the draft is
//! released. A confirmation is never sent twice. Whether it worked is read
//! from the appointments of the account.

mod form;

use std::sync::atomic::{AtomicU64, Ordering};

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::MutexGuard;

use self::form::{Patient, blank, complete_address, confirmation, notices, obstacle};
use crate::account::{Account, Session};
use crate::http::Reply;
use crate::model::{
    Address, Appointments, BookingPlan, OwnAppointment, ProfileDetails, ReasonName, VisitReason,
};
use crate::slots::{choose, instant, insured, practice_in};
use crate::{Client, Country, Error, Insurance, SlotsQuery};

const DRAFT: &str = "/online_booking/draft.json";
const PATIENTS: &str = "/account/master_patients.json";
const SELECT: &str = "/online_booking/api/slot_selection_funnel/v1/select_slot";
const FORM: &str = "/online_booking/api/checkout/v1/patient_form";
const CONFIRM: &str = "/online_booking/api/checkout/v1/patient_confirm";

/// The number of the next reservation, of any account.
static RESERVATIONS: AtomicU64 = AtomicU64::new(0);

/// How often to look for a new appointment, which can take a moment.
const LOOKS: usize = 3;

/// The reasons to cancel an appointment that Doctolib knows.
pub const CANCEL_REASONS: [&str; 6] = [
    "unspecified",
    "emergency",
    "sickness",
    "logistical_issue",
    "holidays",
    "commuting_issue",
];

/// An appointment to book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Order {
    /// The address of the profile, as in a search result.
    pub url: String,
    /// The start, as `slots` lists it, or like `2027-01-31 09:00`.
    pub start: String,
    /// The kind of appointment: its number or a part of its name. Not needed
    /// if there is only one.
    pub reason: Option<String>,
    pub insurance: Option<Insurance>,
    /// Whether the patient was at the practice before.
    pub known: bool,
    /// The name of the person it is for. Default the user.
    pub person: Option<String>,
    /// The address of the patient. It is used only if the practice wants one
    /// and the account has none.
    pub address: Option<Address>,
}

/// An appointment that Doctolib holds for the user for a few minutes.
#[derive(Debug)]
pub struct Reservation {
    pub plan: BookingPlan,
    number: u64,
    start: Timestamp,
    /// What confirms it. It has personal data.
    body: Value,
}

#[derive(Deserialize)]
struct Person {
    uuid: String,
    kind: Option<String>,
    first_name: Option<String>,
    last_name: Option<String>,
    birthdate: Option<String>,
    insurance_sector: Option<String>,
}

impl Person {
    /// The insurance of the order, else the one in the account.
    fn insurance(&self, order: &Order) -> Option<Insurance> {
        let own = self.insurance_sector.as_deref();
        order
            .insurance
            .or_else(|| own.and_then(Insurance::from_name))
    }

    fn name(&self) -> String {
        crate::keywords::full_name(&[self.first_name.clone(), self.last_name.clone()])
    }

    /// Whether `name` is the first name or the whole one.
    fn is(&self, name: &str) -> bool {
        let same = |own: &str| own.to_lowercase() == name.trim().to_lowercase();
        self.first_name.as_deref().is_some_and(same) || same(&self.name())
    }
}

/// The person with that name, or the user.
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
    let message = format!("name one person of the account: {}", names.join(", "));
    Err(Error::InvalidInput(message))
}

/// Whether the answer says that there is no draft. A failure does not.
fn no_draft(reply: &Reply) -> bool {
    reply.missing || (reply.success && blank(&reply.body))
}

/// The time of `times` that `start` names, in full or up to the minute.
fn choose_time(times: &[String], start: &str) -> Option<String> {
    let start = start.trim().replace(' ', "T");
    let minute = start.len() == "2027-01-31T09:00".len();
    let is = |time: &&String| **time == start || (minute && time.starts_with(&start));
    times.iter().find(is).cloned()
}

/// The answer to a change, or `None` if it got lost, so that nobody knows
/// whether the change happened. Fails if Doctolib did not take the request.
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

/// The appointments that are still to come.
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
    /// The time that `start` names, and the practice that has it. Asks one
    /// practice after the other, to know the address.
    async fn offer(
        &self,
        profile: &ProfileDetails,
        reason: &VisitReason,
        query: &SlotsQuery,
        practice: Option<u64>,
        start: &str,
    ) -> Result<(String, u64), Error> {
        let practices = practice.map_or_else(|| reason.practice_ids.clone(), |id| vec![id]);
        let (mut found, mut candidates) = (Vec::new(), Vec::new());
        for practice in practices {
            let free = self.free(profile, reason, query, Some(practice));
            let times = free.await?.slots;
            found.extend(choose_time(&times, start).map(|time| (time, practice)));
            candidates.extend(times);
        }
        if let [_, (_, second), ..] = &found[..] {
            let message = format!(
                "several practices of the profile have that time: name one at the end of the \
                 address, like ?pid=practice-{second}"
            );
            return Err(Error::InvalidInput(message));
        }
        candidates.sort_unstable();
        candidates.dedup();
        found.pop().ok_or(Error::SlotTaken { candidates })
    }
}

impl Account {
    /// A request that changes something, or belongs to one that does.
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
        // After a lost answer the token is unknown, so the next request reads
        // a new one.
        let reply = sent.await?;
        session.token = reply.token.clone().or(token);
        Ok(reply)
    }

    /// Holds the appointment for the user, and tells what would be booked.
    /// Books nothing: [`Self::confirm`] does, and [`Self::release`] gives it
    /// back.
    pub async fn reserve(&self, client: &Client, order: &Order) -> Result<Reservation, Error> {
        if client.country != Country::Germany
            || Country::of_url(&order.url).is_some_and(|country| country != Country::Germany)
        {
            let message = "appointments can be booked in Germany only";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let day = order
            .start
            .trim()
            .get(..10)
            .and_then(|day| day.parse().ok());
        let day = day.ok_or_else(|| {
            let message = format!("{:?} is not a time like 2027-01-31 09:00", order.start);
            Error::InvalidInput(message)
        })?;
        let query = SlotsQuery {
            url: order.url.clone(),
            reason: order.reason.clone(),
            insurance: order.insurance,
            new_patient: !order.known,
            from: Some(day),
            days: 1,
        };
        let practice = practice_in(&order.url);
        let profile = client.profile(&order.url).await?;
        let reason = choose(&profile, &query, practice)?;
        let free = client.offer(&profile, reason, &query, practice, &order.start);
        let (time, practice) = free.await?;
        let start = instant(&time)?;

        let mut session = self.ready().await?;
        if self.find(start).await?.is_some() {
            let message = "you already have an appointment at that time";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let people: Vec<Person> = self.http.get(PATIENTS, &[]).await?;
        let person = choose_person(&people, order.person.as_deref())?;
        let held = self.exchange(&mut session, Method::GET, DRAFT, &[], None);
        if !no_draft(&held.await?) {
            return Err(website("another booking is open", &profile.url));
        }

        let insurance = person.insurance(order);
        // The insurance in the account can be another one than the search had.
        let agendas = reason.calendars(insurance, !order.known);
        if agendas.is_empty() || insurance.is_some_and(|own| !insured(reason, own)) {
            let message = "the insurance in your account cannot book this kind of appointment";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let body = json!({
            "source_action": "profile",
            "start_date": time,
            "profile_id": profile.id,
            "insurance_sector": insurance.map(Insurance::name),
            "visit_motive_ids": [reason.id],
            "new_patient": !order.known,
            "agenda_ids": agendas,
            "practice_ids": [practice],
            "master_patient_uuid": person.uuid,
        });
        let born = person.birthdate.as_deref();
        let patient = Patient {
            known: order.known,
            born: born.and_then(|born| born.get(..10)?.parse().ok()),
            address: order.address.clone(),
        };
        // From here on there can be a draft of this order, also if this is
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
        let body = confirmation(&form, !order.known);
        Ok(Reservation {
            plan: BookingPlan {
                start: time,
                name: profile.name.clone(),
                address: place.map_or_else(Address::default, |place| place.address.clone()),
                visit_reason: ReasonName {
                    id: reason.id,
                    name: reason.name.clone(),
                },
                patient: person.name(),
                patient_address,
                new_patient: body["draft"]["new_patient"] == true,
                insurance,
                price: reason.price,
                notices,
                url: profile.url.clone(),
            },
            number,
            start,
            body,
        })
    }

    /// Makes the draft and reads its form.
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
            return Err(website("Doctolib refuses to reserve it", url));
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
        // Never book for somebody else than the plan says.
        if form.body["patient"]["uuid"] != *person.uuid {
            return Err(website("Doctolib chose another person", url));
        }
        let address = complete_address(&mut form.body, patient.address.as_ref())?;
        Ok((rules, form.body, address))
    }

    /// Books the appointment. Sends the confirmation once and never again.
    pub async fn confirm(&self, reservation: Reservation) -> Result<OwnAppointment, Error> {
        let Reservation {
            plan,
            number,
            start,
            body,
        } = reservation;
        let mut session = self.session.lock().await;
        if session.fresh() && session.held.is_some_and(|held| held != number) {
            // The confirmation would book the newer one.
            let message = "another appointment was reserved after this one";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        if !session.fresh() || session.held.is_none() {
            drop(session);
            self.release().await?;
            let message = "the appointment is not reserved any more, book again";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let sent = self.exchange(&mut session, Method::POST, CONFIRM, &[], Some(&body));
        let sent = match unless_unsent(sent.await) {
            Ok(sent) => sent,
            Err(error) => return Err(self.give_up(&mut session, error).await),
        };
        let refusal = match sent {
            Some(reply) if !reply.success => "Doctolib refuses to book it",
            reply => {
                if let Some(own) = self.look(start).await? {
                    session.held = None;
                    return Ok(own);
                }
                // Unless Doctolib names another step, it can still appear.
                let step = |reply: Reply| {
                    reply.body["redirection"].is_string() && reply.body["final_step"] != true
                };
                if !reply.is_some_and(step) {
                    return Err(Error::OutcomeUnknown);
                }
                "Doctolib wants another step"
            }
        };
        let refusal = website(refusal, &plan.url);
        Err(self.give_up(&mut session, refusal).await)
    }

    /// Looks for a new appointment, which can take a moment to appear.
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

    /// Gives a reserved appointment back. Leaves a booking alone that is not
    /// from this account value, like one in the browser.
    pub async fn release(&self) -> Result<(), Error> {
        if self.session.lock().await.held.is_none() {
            return Ok(());
        }
        let mut session = self.ready().await?;
        self.give_back(&mut session).await
    }

    /// Discards the draft after an error, and returns that. Says so if the
    /// draft may be left.
    async fn give_up(&self, session: &mut Session, error: Error) -> Error {
        match self.give_back(session).await {
            Ok(()) => error,
            Err(_) => Error::NotReleased {
                reason: error.to_string(),
            },
        }
    }

    /// Discards the draft. Tries it again with a new token, since the one
    /// after a refused request can be old.
    async fn give_back(&self, session: &mut Session) -> Result<(), Error> {
        for _ in 0..2 {
            let discard = self.exchange(session, Method::DELETE, DRAFT, &[], None);
            if discard.await.is_ok_and(|reply| reply.success) {
                session.held = None;
                return Ok(());
            }
            // There can be none, which is as good.
            let left = self.exchange(session, Method::GET, DRAFT, &[], None);
            if left.await.is_ok_and(|left| no_draft(&left)) {
                session.held = None;
                return Ok(());
            }
            session.token = None;
        }
        Err(Error::NotReleased {
            reason: "nothing is booked".to_owned(),
        })
    }

    /// The appointment of the user that starts then.
    async fn find(&self, start: Timestamp) -> Result<Option<OwnAppointment>, Error> {
        let mut all = coming(self.list().await?);
        Ok(all.find(|own| instant(&own.start).ok() == Some(start)))
    }

    /// The next appointment of the user with that number.
    pub async fn appointment(&self, id: &str) -> Result<OwnAppointment, Error> {
        let _session = self.ready().await?;
        let mut all = coming(self.list().await?);
        let own = all.find(|own| own.id.as_deref() == Some(id));
        own.ok_or_else(|| {
            let message = format!("no coming appointment has the number {id:?}");
            Error::NotFound(message)
        })
    }

    /// Cancels an appointment of [`Self::appointment`]. `reason` is one of
    /// [`CANCEL_REASONS`], and the practice can read `message`.
    pub async fn cancel(&self, id: &str, reason: &str, message: &str) -> Result<(), Error> {
        let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !plain || !CANCEL_REASONS.contains(&reason) {
            let message = format!("the reason must be one of {}", CANCEL_REASONS.join(", "));
            return Err(Error::InvalidInput(message));
        }
        let mut session: MutexGuard<'_, Session> = self.ready().await?;
        let path = format!("/account/appointments/{id}");
        let body = json!({ "reason": reason, "message": message });
        let sent = self.exchange(&mut session, Method::DELETE, &path, &[], Some(&body));
        let done = unless_unsent(sent.await)?.is_some_and(|reply| reply.success);
        let list = self.list().await.map_err(|_| Error::OutcomeUnknown)?;
        // The list tells whether it worked. If it is not whole, only together
        // with the answer.
        let more = list.more;
        match coming(list).find(|own| own.id.as_deref() == Some(id)) {
            Some(_) => Err(Error::NotCanceled),
            None if more && !done => Err(Error::OutcomeUnknown),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_a_whole_time_only() {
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
