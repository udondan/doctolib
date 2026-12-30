//! Books and cancels appointments of the user.
//!
//! Doctolib books in steps: it holds the appointment as a draft, asks for what
//! the practice wants to know, and books when that is confirmed. Nothing here
//! guesses an answer: what needs one is left to the website, and the draft is
//! released. A confirmation is never sent twice. Whether it worked is read
//! from the appointments of the account.

use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::MutexGuard;

use crate::account::{Account, Session};
use crate::http::Reply;
use crate::model::{Address, BookingPlan, OwnAppointment, ReasonName, Slots};
use crate::slots::{choose, instant, practice_in};
use crate::{Client, Country, Error, Insurance, SlotsQuery};

const DRAFT: &str = "/online_booking/draft.json";
const PATIENTS: &str = "/account/master_patients.json";
const SELECT: &str = "/online_booking/api/slot_selection_funnel/v1/select_slot";
const FORM: &str = "/online_booking/api/checkout/v1/patient_form";
const CONFIRM: &str = "/online_booking/api/checkout/v1/patient_confirm";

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
}

/// An appointment that Doctolib holds for the user for a few minutes.
#[derive(Debug)]
pub struct Reservation {
    pub plan: BookingPlan,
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
}

impl Person {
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

/// Whether there is nothing in an answer, or only `null`.
fn blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.iter().all(blank),
        Value::Object(map) => map.values().all(blank),
        _ => false,
    }
}

/// Whether the answer says that there is no draft. A failure does not.
fn no_draft(reply: &Reply) -> bool {
    reply.missing || (reply.success && blank(&reply.body))
}

/// The text of a notice, which can have HTML.
fn plain(html: &str) -> String {
    let mut parts = html.split('<');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        text.push(' ');
        text.push_str(part.split_once('>').map_or("", |(_, text)| text));
    }
    let text = text.replace("&nbsp;", " ").replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The notices of the practice for an appointment. Fails if one of them does
/// not allow it, or asks something.
fn notices(rules: &Value, known: bool) -> Result<Vec<String>, String> {
    let mut notices = Vec::new();
    for rule in rules.as_array().into_iter().flatten() {
        let body = plain(rule["body"].as_str().unwrap_or_default());
        let new_only = rule["predicate"][0] == "new_patient";
        match rule["action"].as_str() {
            Some("booking") => notices.push(body),
            Some("deny_booking") if new_only && !known => {}
            _ if new_only => return Err(format!("it is for new patients only: {body}")),
            _ => return Err(format!("the practice has a condition: {body}")),
        }
    }
    Ok(notices)
}

/// Why the website has to finish a booking, if it has to.
fn obstacle(form: &Value) -> Option<&'static str> {
    let (draft, patient) = (&form["draft"], &form["patient"]);
    let wants = &draft["booking_requirements"];
    let fields = &wants["fields"];
    let yes = |value: &Value| value.as_bool() == Some(true);
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let missing = |field: &str, value: &str| yes(&fields[field]) && blank(&patient[value]);
    let open = list(&wants["custom_fields"]).into_iter().any(|field| {
        let id = field["id"].as_str().map(str::to_owned);
        let id = id.unwrap_or_else(|| field["id"].to_string());
        field["required"] != false && blank(&wants["custom_fields_values"][id])
    });
    let unanswered = list(&wants["qualification_answers"]);
    let unanswered = unanswered.iter().any(|answer| answer["value"].is_null());
    let checks = [
        (!draft.is_object(), "Doctolib wants another step first"),
        (yes(&draft["rejected"]), "the time is not free any more"),
        (
            !blank(&draft["error_message"]),
            "Doctolib reports a problem with it",
        ),
        (yes(&draft["payment_required"]), "it needs a payment"),
        (
            yes(&draft["slot"]["vm_bookable_on_request"]),
            "the practice has to accept it first",
        ),
        (yes(&fields["requires_referrer"]), "it needs a referral"),
        (
            !blank(&wants["patient_questions"]) || open || unanswered,
            "the practice asks questions",
        ),
        (
            !yes(&patient["is_complete"])
                || missing("requires_gender", "gender")
                || missing("requires_maiden_name", "maiden_name")
                || missing("requires_postal_address_fields", "address"),
            "details of the patient are missing in the account",
        ),
    ];
    checks.into_iter().find(|(is, _)| *is).map(|(_, why)| why)
}

/// What confirms the appointment: the form as Doctolib filled it in.
fn confirmation(form: &Value, new_patient: bool) -> Value {
    let (draft, patient) = (&form["draft"], &form["patient"]);
    let wants = &draft["booking_requirements"];
    let mut person = serde_json::Map::new();
    for field in [
        "uuid",
        "authorization_access_declaration",
        "address",
        "biological_sex",
        "birthdate",
        "city_of_birth_id",
        "city",
        "country_of_birth_id",
        "email",
        "first_name",
        "gender",
        "legal_gender",
        "insurance_sector",
        "last_name",
        "maiden_name",
        "phone_number",
        "place_of_birth_unknown",
        "national_health_identifier",
        "zipcode",
    ] {
        // An address of somebody else is not one of the patient.
        let own = patient[format!("has_own_{field}")] != false;
        if own && !blank(&patient[field]) {
            person.insert(field.to_owned(), patient[field].clone());
        }
    }
    let consented = patient["consented"].as_bool() == Some(true);
    person.insert("consented".to_owned(), consented.into());
    person.insert("consented_at".to_owned(), consented.into());
    let answers = wants["qualification_answers"].as_array();
    let answers = answers.into_iter().flatten().map(|answer| {
        let id = &answer["id"];
        let id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
        (id, answer["value"].clone())
    });
    let known = patient["new_patient"].as_bool();
    json!({
        "account": { "patient_question_answers_attributes": [] },
        "patient": {},
        "master_patient": person,
        "draft": {
            "qualification_answers": answers.collect::<serde_json::Map<_, _>>(),
            "new_patient": known.unwrap_or(new_patient),
            "custom_fields_values": wants["custom_fields_values"],
            "profile_id": form["profile"]["id"],
        },
    })
}

/// The time of `slots` that `start` names.
fn choose_time(slots: &Slots, start: &str) -> Result<String, Error> {
    let start = start.trim().replace(' ', "T");
    let found = slots.slots.iter().find(|time| time.starts_with(&start));
    found.cloned().ok_or_else(|| Error::SlotTaken {
        candidates: slots.slots.clone(),
    })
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

fn website(why: impl Into<String>, url: &str) -> Error {
    Error::NeedsWebsite {
        reason: why.into(),
        url: url.to_owned(),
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
            from: Some(day),
            days: 1,
        };
        let practice = practice_in(&order.url);
        let profile = client.profile(&order.url).await?;
        let reason = choose(&profile, &query, practice)?;
        let slots = client.free(&profile, reason, &query, practice).await?;
        let time = choose_time(&slots, &order.start)?;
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

        let practices = practice.map_or_else(|| reason.practice_ids.clone(), |id| vec![id]);
        let body = json!({
            "source_action": "profile",
            "start_date": time,
            "profile_id": profile.id,
            "insurance_sector": order.insurance.map(Insurance::name),
            "visit_motive_ids": [reason.id],
            "new_patient": !order.known,
            "agenda_ids": reason.agenda_ids,
            "practice_ids": practices,
            "master_patient_uuid": person.uuid,
        });
        let held = self.hold(&mut session, &body, &person.uuid, order.known, &profile.url);
        let (notices, form) = match held.await {
            Ok(held) => held,
            Err(error) => {
                // The error matters more than whether there was a draft.
                let released = self.give_back(&mut session).await;
                tracing::info!(released = released.is_ok(), "gave up the reservation");
                return Err(error);
            }
        };
        let place = profile
            .practices
            .iter()
            .find(|place| place.ids.iter().any(|id| practices.contains(id)));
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
                new_patient: body["draft"]["new_patient"] == true,
                insurance: order.insurance,
                price: reason.price,
                notices,
                url: profile.url.clone(),
            },
            start,
            body,
        })
    }

    /// Makes the draft and reads its form.
    async fn hold(
        &self,
        session: &mut Session,
        body: &Value,
        person: &str,
        known: bool,
        url: &str,
    ) -> Result<(Vec<String>, Value), Error> {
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
        let rules = notices(&reply.body["draft_rules"], known);
        let rules = rules.map_err(|why| website(why, url))?;
        let query = [("master_patient_uuid", person.to_owned())];
        let form = self.exchange(session, Method::GET, FORM, &query, None);
        let form = form.await?;
        if let Some(why) = obstacle(&form.body) {
            return Err(website(why, url));
        }
        // Never book for somebody else than the plan says.
        if form.body["patient"]["uuid"] != person {
            return Err(website("Doctolib chose another person", url));
        }
        Ok((rules, form.body))
    }

    /// Books the appointment. Sends the confirmation once and never again.
    pub async fn confirm(&self, reservation: Reservation) -> Result<OwnAppointment, Error> {
        let Reservation { plan, start, body } = reservation;
        let mut session = self.session.lock().await;
        if !session.fresh() {
            drop(session);
            self.release().await?;
            let message = "the reservation is too old and was given back, book again";
            return Err(Error::InvalidInput(message.to_owned()));
        }
        let sent = self.exchange(&mut session, Method::POST, CONFIRM, &[], Some(&body));
        let refusal = match unless_unsent(sent.await)? {
            Some(reply) if !reply.success => "Doctolib refuses to book it",
            reply => {
                if let Some(own) = self.look(start).await? {
                    return Ok(own);
                }
                // Without another step, it can still appear later.
                if reply.is_none_or(|reply| reply.body["final_step"] == true) {
                    return Err(Error::OutcomeUnknown);
                }
                "Doctolib wants another step"
            }
        };
        self.give_back(&mut session).await?;
        Err(website(refusal, &plan.url))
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

    /// Gives a reserved appointment back.
    pub async fn release(&self) -> Result<(), Error> {
        let mut session = self.ready().await?;
        self.give_back(&mut session).await
    }

    /// Discards the draft. Tries it again with a new token, since the one
    /// after a refused request can be old.
    async fn give_back(&self, session: &mut Session) -> Result<(), Error> {
        for _ in 0..2 {
            let discard = self.exchange(session, Method::DELETE, DRAFT, &[], None);
            if discard.await.is_ok_and(|reply| reply.success) {
                return Ok(());
            }
            // There can be none, which is as good.
            let left = self.exchange(session, Method::GET, DRAFT, &[], None);
            if left.await.is_ok_and(|left| no_draft(&left)) {
                return Ok(());
            }
            session.token = None;
        }
        Err(Error::NotReleased)
    }

    /// The appointment of the user that starts then.
    async fn find(&self, start: Timestamp) -> Result<Option<OwnAppointment>, Error> {
        let list = self.list().await?;
        let mut all = list.confirmed.into_iter().chain(list.pending);
        Ok(all.find(|own| !own.canceled && instant(&own.start).ok() == Some(start)))
    }

    /// The next appointment of the user with that number.
    pub async fn appointment(&self, id: &str) -> Result<OwnAppointment, Error> {
        let _session = self.ready().await?;
        self.own(id).await?.ok_or_else(|| {
            let message = format!("no coming appointment has the number {id:?}");
            Error::NotFound(message)
        })
    }

    async fn own(&self, id: &str) -> Result<Option<OwnAppointment>, Error> {
        let list = self.list().await?;
        let mut all = list.confirmed.into_iter().chain(list.pending);
        Ok(all.find(|own| !own.canceled && own.id.as_deref() == Some(id)))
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
        unless_unsent(sent.await)?;
        // The list tells whether it worked, not the answer.
        match self.own(id).await {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(Error::NotCanceled),
            Err(_) => Err(Error::OutcomeUnknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_notices() {
        let info =
            json!({ "action": "booking", "body": "<p>Bitte <b>nüchtern</b>&nbsp;kommen</p>" });
        let new = json!({ "action": "deny_booking", "predicate": ["new_patient"], "body": "Neu" });
        let age =
            json!({ "action": "deny_booking", "predicate": ["patient_age", {}], "body": "18" });
        let read = |rules: &[&Value], known| notices(&json!(rules), known);
        assert_eq!(
            read(&[&info, &new], false).unwrap(),
            ["Bitte nüchtern kommen"]
        );
        assert_eq!(
            read(&[&new], true).unwrap_err(),
            "it is for new patients only: Neu"
        );
        assert!(read(&[&age], false).unwrap_err().ends_with("condition: 18"));
        assert_eq!(notices(&Value::Null, false).unwrap(), [""; 0]);
    }

    #[test]
    fn chooses_a_person() {
        let person = |kind: &str, first: &str| Person {
            uuid: first.to_owned(),
            kind: Some(kind.to_owned()),
            first_name: Some(first.to_owned()),
            last_name: Some("Muster".to_owned()),
        };
        let people = [person("main", "Erika"), person("relative", "Mia")];
        let choose = |name| choose_person(&people, name).map(|person| &*person.uuid);
        assert_eq!(choose(None).unwrap(), "Erika");
        assert_eq!(choose(Some(" mia")).unwrap(), "Mia");
        assert_eq!(choose(Some("Mia Muster")).unwrap(), "Mia");
        let error = choose(Some("Max")).unwrap_err().to_string();
        assert!(error.ends_with("Erika Muster, Mia Muster"), "{error}");
    }

    /// A form that can be confirmed.
    fn form() -> Value {
        json!({
            "draft": { "slot": {}, "booking_requirements": {
                "fields": { "requires_gender": true },
                "custom_fields": [{ "id": 5 }, { "id": "6", "required": false }],
                "custom_fields_values": { "5": "x" },
                "qualification_answers": [{ "id": 8, "value": true }],
            } },
            "patient": {
                "uuid": "u", "is_complete": true, "gender": false, "email": "a@example.org",
                "has_own_email": false, "phone_number": "1", "consented": true,
            },
            "profile": { "id": 9 },
        })
    }

    #[test]
    fn leaves_open_questions_to_the_website() {
        assert_eq!(obstacle(&form()), None);
        for (pointer, value) in [
            ("/draft", Value::Null),
            ("/draft/rejected", json!(true)),
            ("/draft/error_message", json!("x")),
            ("/draft/payment_required", json!(true)),
            ("/draft/slot/vm_bookable_on_request", json!(true)),
            (
                "/draft/booking_requirements/fields/requires_referrer",
                json!(true),
            ),
            (
                "/draft/booking_requirements/patient_questions",
                json!([{ "id": 1 }]),
            ),
            (
                "/draft/booking_requirements/custom_fields_values",
                json!({}),
            ),
            (
                "/draft/booking_requirements/qualification_answers",
                json!([{ "id": 1 }]),
            ),
            ("/patient/is_complete", json!(false)),
            ("/patient/gender", Value::Null),
        ] {
            let mut form = form();
            let (parent, field) = pointer.rsplit_once('/').unwrap();
            form.pointer_mut(parent).unwrap()[field] = value;
            assert!(obstacle(&form).is_some(), "{pointer}");
        }
    }

    #[test]
    fn confirms_what_doctolib_filled_in() {
        let body = confirmation(&form(), true);
        assert_eq!(
            body["master_patient"],
            json!({
                "uuid": "u", "gender": false, "phone_number": "1",
                "consented": true, "consented_at": true,
            })
        );
        assert_eq!(
            body["draft"],
            json!({
                "qualification_answers": { "8": true }, "new_patient": true,
                "custom_fields_values": { "5": "x" }, "profile_id": 9,
            })
        );
        // Doctolib knows better whether the patient is new.
        let mut form = form();
        form["patient"]["new_patient"] = json!(false);
        assert_eq!(confirmation(&form, true)["draft"]["new_patient"], false);
    }
}
