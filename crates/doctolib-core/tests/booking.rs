//! Booking and cancellation tests against a fake server that mimics what
//! Doctolib's website does. All people and practices are made up.

mod common;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::response::{Html, IntoResponse as _, Response};
use common::Server;
use doctolib_core::{Account, Country, Error, Insurance, Login, Order};
use serde_json::{Value, json};

const TIME: &str = "2099-01-20T09:00:00.000+01:00";

const REQUEST_PAGE: &str = "/online_booking/draft/appointment_request_document?x=1";

/// How the server deviates from a successful booking.
#[derive(Clone, Copy, PartialEq)]
enum Case {
    Fine,
    /// The slot is gone.
    Taken,
    /// Doctolib rejects the reservation or the confirmation.
    Refused,
    RefusedAtTheEnd,
    Blocked,
    /// The practice asks for something.
    Question,
    Condition,
    /// Doctolib selects a different person.
    Swapped,
    /// The response to the confirmation is lost, after or before booking.
    Lost,
    LostBefore,
    /// Doctolib asks for another step, or claims success but lists nothing.
    Step,
    Hidden,
    /// Listing appointments fails after the confirmation.
    Silent,
    /// The draft can't be discarded.
    Stuck,
    /// It's unclear whether a draft exists: the server returns an error or a
    /// page.
    Unsure,
    Page,
    /// Doctolib rejects the cancellation, or claims success but still lists
    /// the appointment.
    Kept,
    Lasting,
    /// The response is lost and the list is incomplete.
    Partial,
    /// The form requires the website and the draft can't be discarded.
    StuckQuestion,
    /// The confirmation returns nothing useful and no appointment appears.
    Empty,
    /// Two practices with different slots, or with the same one.
    TwoPlaces,
    SameTime,
    /// The appointment only accepts public insurance.
    PublicOnly,
    /// Two people have appointments at the same time.
    Twice,
    /// The session expires.
    Expired,
    /// The user already has an open draft.
    Open,
    /// The practice has to approve the appointment, which the list of slots or
    /// only the form says.
    Request,
    Flagged,
    /// Doctolib wants a request although nothing said so before.
    Surprise,
    /// Doctolib rejects the request, or the response is lost.
    RequestRefused,
    RequestLost,
    /// The appointment type is only for private patients, or for either.
    PrivateOnly,
    Either,
}

impl Case {
    fn is_request(self) -> bool {
        matches!(
            self,
            Self::Request | Self::Flagged | Self::RequestRefused | Self::RequestLost
        )
    }
}

#[derive(Default)]
struct State {
    draft: bool,
    booked: bool,
    confirmed: usize,
    /// Counter in the token that the next change must send.
    token: usize,
}

struct Doctolib {
    server: Server,
    state: Arc<Mutex<State>>,
}

fn answer(case: Case, state: &mut State, parts: &Parts, body: &str) -> Response {
    let (method, path) = (&parts.method, parts.uri.path());
    let change = *method != Method::GET;
    if change {
        let token = parts.headers.get("x-csrf-token");
        if token.is_none_or(|token| *token != format!("t+{}", state.token)) {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        state.token += 1;
    }
    let header = [("x-csrf-token", format!("t+{}", state.token))];
    let reply = |body: Value| (header.clone(), Json(body)).into_response();
    match path {
        "/auth/patient_de" | "/auth/patient_fr" | "/auth/patient_it" => {
            let cookie = "_doctolib_idp_access_token=t; Path=/";
            (
                StatusCode::FOUND,
                [("location", "/"), ("set-cookie", cookie)],
            )
                .into_response()
        }
        // Tokens may also come from a page.
        "/account/appointments" if case == Case::Kept => (header, Html("")).into_response(),
        "/account/appointments" => {
            let token = state.token;
            Html(format!(
                "<head><meta name=\"csrf-token\" content=\"t&#43;{token}\">"
            ))
            .into_response()
        }
        "/account/appointments.json" if case == Case::Silent && state.confirmed > 0 => {
            StatusCode::BAD_GATEWAY.into_response()
        }
        "/account/appointments.json" => appointments(case, state.booked),
        "/account/appointments/a-1" => {
            assert!(body.contains("\"reason\":\"cannot_attend\""), "{body}");
            assert!(body.contains("Danke") || case == Case::Silent, "{body}");
            state.booked = matches!(case, Case::Kept | Case::Lasting);
            match case {
                Case::Kept => StatusCode::BAD_REQUEST.into_response(),
                Case::Lost | Case::Partial => StatusCode::BAD_GATEWAY.into_response(),
                Case::Blocked => StatusCode::FORBIDDEN.into_response(),
                _ => reply(json!({})),
            }
        }
        "/account/master_patients.json" => Json(json!([
            { "uuid": "u-1", "kind": "main", "first_name": "Erika", "last_name": "Muster" },
            { "uuid": "u-2", "kind": "relative", "first_name": "Mia", "last_name": "Muster",
                "birthdate": "2020-05-01", "insurance_sector": "private" },
        ]))
        .into_response(),
        "/online_booking/draft.json" if *method == Method::DELETE => {
            if matches!(
                case,
                Case::Stuck | Case::Unsure | Case::Page | Case::StuckQuestion
            ) {
                return StatusCode::NOT_FOUND.into_response();
            }
            let held = std::mem::take(&mut state.draft);
            let status = if held {
                StatusCode::OK
            } else {
                StatusCode::NOT_FOUND
            };
            (status, header, Json(json!({}))).into_response()
        }
        "/online_booking/draft.json" if state.draft && case == Case::Unsure => {
            StatusCode::BAD_REQUEST.into_response()
        }
        "/online_booking/draft.json" if state.draft && case == Case::Page => {
            Html("sign in").into_response()
        }
        "/online_booking/draft.json" => {
            let open = state.draft || case == Case::Open;
            reply(json!({ "draft": open.then(|| json!({ "id": 1 })) }))
        }
        path if path.ends_with("/select_slot") => select(case, state, body, &reply),
        path if path.ends_with("/patient_form") => reply(form(case, parts.uri.query().unwrap())),
        path if path.ends_with("/appointment_request/v1/confirm") => {
            request(case, state, body, &reply)
        }
        path if path.ends_with("/patient_confirm") => confirm(case, state, body, &reply),
        "/availabilities.json"
            if case == Case::TwoPlaces && parts.uri.query().unwrap().contains("practice_ids=4") =>
        {
            // The other practice offers this slot.
            Json(json!({ "availabilities": [{
                "slots": ["2099-01-20T11:00:00.000+01:00"], "appointment_request_slots": [TIME],
            }] }))
            .into_response()
        }
        "/availabilities.json" => free_times(case),
        _ => profile(case),
    }
}

/// Sends the request to the practice.
fn request(
    case: Case,
    state: &mut State,
    body: &str,
    reply: &impl Fn(Value) -> Response,
) -> Response {
    assert!(state.draft && state.confirmed == 1 && body.is_empty());
    state.confirmed += 1;
    if case == Case::RequestRefused {
        return StatusCode::BAD_REQUEST.into_response();
    }
    (state.booked, state.draft) = (true, false);
    if case == Case::RequestLost {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    reply(json!({ "redirection": "/online_booking/draft/confirmation" }))
}

fn appointments(case: Case, booked: bool) -> Response {
    let own = json!({ "id": "a-1", "start_date": "2099-01-20T08:00:00Z" });
    let other = json!({ "id": "a-9", "start_date": "2099-01-20T08:00:00Z" });
    let list = match (booked, case) {
        (false, _) => vec![],
        (true, Case::Twice) => vec![own, other],
        (true, _) => vec![own],
    };
    let more = case == Case::Partial;
    let kind = if case.is_request() {
        "pending"
    } else {
        "confirmed"
    };
    Json(json!({ "data": { kind: list, "has_next_page": more } })).into_response()
}

/// Two available slots, one covered by a substitute, plus one on request. For
/// a request, only that one.
fn free_times(case: Case) -> Response {
    if case.is_request() && case != Case::Flagged {
        // The website expects these among the other slots too.
        return Json(json!({ "availabilities": [{
            "slots": [TIME], "appointment_request_slots": [TIME],
        }] }))
        .into_response();
    }
    Json(json!({ "availabilities": [{
        "slots": [TIME, "2099-01-20T10:00:00.000+01:00"],
        "substitution": { "Dr. Max Beispiel": { "slots": [TIME], "status": "substitute" } },
        "appointment_request_slots": ["2099-01-20T12:00:00.000+01:00"],
    }] }))
    .into_response()
}

fn profile(case: Case) -> Response {
    Json(json!({ "data": {
            "profile": { "id": 9, "name_with_title": "Dr. Erika Muster" },
            "places": [
                { "address": "Musterweg 2", "practice_ids": [4] },
                { "address": "Musterweg 1", "practice_ids": [3] },
            ],
            "visit_motives": [{ "id": 1, "name": "Kontrolle", "configurations": match case {
                Case::PublicOnly => json!([{ "insurance": "public" }]),
                Case::PrivateOnly => json!([{ "insurance": "private" }]),
                Case::Either => json!([{ "insurance": "public" }, { "insurance": "private" }]),
                _ => Value::Null,
            } }],
            "agendas": if matches!(case, Case::TwoPlaces | Case::SameTime) {
                json!([
                    { "id": 2, "practice_id": 3, "visit_motive_ids": [1] },
                    { "id": 5, "practice_id": 4, "visit_motive_ids": [1] },
                ])
            } else {
                json!([{ "id": 2, "practice_id": 3, "visit_motive_ids": [1] }])
            },
        } }))
    .into_response()
}

fn select(
    case: Case,
    state: &mut State,
    body: &str,
    reply: &impl Fn(Value) -> Response,
) -> Response {
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["start_date"], TIME);
    assert_eq!(body["profile_id"], 9);
    assert_eq!(body["practice_ids"], json!([3]));
    match case {
        Case::Taken => return reply(json!({ "errors": [{ "error_code": "unavailable_slot" }] })),
        Case::Refused => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Case::Expired => return StatusCode::UNAUTHORIZED.into_response(),
        _ => state.draft = true,
    }
    let action = if case == Case::Condition {
        "deny_booking"
    } else {
        "booking"
    };
    let rule = json!({ "action": action, "body": "<p>Bitte nüchtern kommen</p>" });
    reply(json!({ "draft_rules": [rule], "redirection": "/booking" }))
}

fn form(case: Case, query: &str) -> Value {
    let person = query.strip_prefix("master_patient_uuid=").unwrap();
    let person = if case == Case::Swapped { "u-3" } else { person };
    let questions = if matches!(case, Case::Question | Case::StuckQuestion) {
        json!([{ "id": 1 }])
    } else {
        json!([])
    };
    json!({
        "draft": {
            "slot": { "vm_bookable_on_request": case.is_request() },
            "booking_requirements": { "patient_questions": questions },
        },
        "patient": {
            "uuid": person, "first_name": "x", "last_name": "x", "birthdate": "1990-01-01",
            "gender": true, "maiden_name": "x", "place_of_birth_unknown": true,
            "national_health_identifier": "x",
        },
        "profile": { "id": 9 },
    })
}

fn confirm(
    case: Case,
    state: &mut State,
    body: &str,
    reply: &impl Fn(Value) -> Response,
) -> Response {
    let body: Value = serde_json::from_str(body).unwrap();
    assert!(state.draft);
    state.confirmed += 1;
    match case {
        Case::RefusedAtTheEnd => return StatusCode::BAD_REQUEST.into_response(),
        Case::Blocked => return StatusCode::FORBIDDEN.into_response(),
        Case::LostBefore => return StatusCode::BAD_GATEWAY.into_response(),
        Case::Surprise => return reply(json!({ "redirection": REQUEST_PAGE })),
        _ if case.is_request() => return reply(json!({ "redirection": REQUEST_PAGE })),
        Case::Step => return reply(json!({ "redirection": "/conflict" })),
        Case::Empty => return StatusCode::OK.into_response(),
        Case::Hidden => return reply(json!({ "final_step": true })),
        _ => {}
    }
    assert_eq!(body["draft"]["profile_id"], 9);
    state.booked = true;
    state.draft = false;
    match case {
        Case::Lost => StatusCode::BAD_GATEWAY.into_response(),
        _ => reply(json!({ "redirection": "/done", "final_step": true })),
    }
}

impl Doctolib {
    async fn start(case: Case) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        let server = Server::start(move |parts, body| {
            answer(case, &mut shared.lock().unwrap(), parts, body)
        });
        Self {
            server: server.await,
            state,
        }
    }

    fn account(&self) -> Account {
        let login = Login::Given("eyJhbGci.x.sig".into());
        Account::new(&self.server.client(), &self.server.config, login).unwrap()
    }

    /// Whether a draft is left, whether it was booked, and the number of
    /// confirmations.
    fn state(&self) -> (bool, bool, usize) {
        let state = self.state.lock().unwrap();
        (state.draft, state.booked, state.confirmed)
    }
}

fn order() -> Order {
    Order {
        url: "/x/erika-muster?pid=practice-3".to_owned(),
        start: "2099-01-20 09:00".to_owned(),
        insurance: Some(Insurance::Public),
        ..Order::default()
    }
}

#[tokio::test]
async fn books_an_appointment() {
    let doctolib = Doctolib::start(Case::Fine).await;
    let (client, account) = (doctolib.server.client(), doctolib.account());
    let people = account.people().await.unwrap().people;
    assert_eq!(
        (&*people[0].name, people[0].account_holder),
        ("Erika Muster", true)
    );
    let mia = (
        &*people[1].name,
        people[1].account_holder,
        people[1].insurance,
    );
    assert_eq!(mia, ("Mia Muster", false, Some(Insurance::Private)));
    assert!(people[0].age.is_none() && people[1].age.is_some());
    let reservation = account.reserve(&client, &order()).await.unwrap();
    let plan = &reservation.plan;
    assert_eq!((&*plan.start, &*plan.name), (TIME, "Dr. Erika Muster"));
    assert_eq!(plan.address.street.as_deref(), Some("Musterweg 1"));
    assert_eq!((&*plan.patient, plan.new_patient), ("Erika Muster", true));
    assert_eq!(plan.notices, ["Bitte nüchtern kommen"]);
    assert_eq!(plan.substitute.as_deref(), Some("Dr. Max Beispiel"));
    // Nothing has been booked yet.
    assert_eq!(doctolib.state(), (true, false, 0));

    let booked = account.confirm(reservation).await.unwrap();
    assert_eq!(booked.id.as_deref(), Some("a-1"));
    assert_eq!(doctolib.state(), (false, true, 1));

    // A second reservation at the same time is refused.
    let error = account.reserve(&client, &order()).await.unwrap_err();
    assert!(error.to_string().contains("already have"), "{error}");
}

#[tokio::test]
async fn releases_a_reservation() {
    let doctolib = Doctolib::start(Case::Fine).await;
    let account = doctolib.account();
    let mut order = order();
    order.person = Some("Mia".to_owned());
    order.existing_patient = true;
    order.insurance = None;
    // Without a practice in the URL, all of them are considered.
    order.url = "/x/erika-muster".to_owned();
    let client = doctolib.server.client();
    let plan = account.reserve(&client, &order).await.unwrap().plan;
    // Without an insurance, the one in the account is used.
    assert_eq!(plan.insurance, Some(Insurance::Private));
    assert_eq!((&*plan.patient, plan.new_patient), ("Mia Muster", false));
    account.release().await.unwrap();
    // Releasing twice does no harm.
    account.release().await.unwrap();
    assert_eq!(doctolib.state(), (false, false, 0));
}

#[tokio::test]
async fn leaves_no_draft_behind() {
    for (case, status) in [
        (Case::Taken, "slot_taken"),
        (Case::Refused, "needs_website"),
        (Case::Question, "needs_website"),
        (Case::Condition, "needs_website"),
        (Case::Swapped, "needs_website"),
        (Case::Open, "needs_website"),
        (Case::Expired, "login_required"),
    ] {
        let doctolib = Doctolib::start(case).await;
        let account = doctolib.account();
        let error = account.reserve(&doctolib.server.client(), &order()).await;
        assert_eq!(error.unwrap_err().status(), status);
        assert_eq!(doctolib.state(), (false, false, 0));
    }
}

#[tokio::test]
async fn requests_an_appointment() {
    // The number of confirmations includes the request.
    for (case, on_request, status, state) in [
        (Case::Request, true, "", (false, true, 2)),
        (Case::Flagged, true, "", (false, true, 2)),
        (Case::RequestLost, true, "", (false, true, 2)),
        (
            Case::RequestRefused,
            true,
            "needs_website",
            (false, false, 2),
        ),
        // Never sends a request the user hasn't seen.
        (Case::Surprise, false, "needs_website", (false, false, 1)),
    ] {
        let doctolib = Doctolib::start(case).await;
        let (client, account) = (doctolib.server.client(), doctolib.account());
        let reservation = account.reserve(&client, &order()).await.unwrap();
        assert_eq!(reservation.plan.on_request, on_request);
        assert_eq!(doctolib.state(), (true, false, 0));
        let result = account.confirm(reservation).await;
        assert!(result.as_ref().map_or(true, |own| own.pending));
        let error = result.err().map_or("", |error| error.status());
        assert_eq!((error, doctolib.state()), (status, state));
    }
}

#[tokio::test]
async fn books_and_cancels_abroad() {
    let abroad = async |country, case| {
        let mut doctolib = Doctolib::start(case).await;
        doctolib.server.config.country = country;
        doctolib
    };
    let order = Order {
        insurance: None,
        ..order()
    };
    for (country, case, insurance) in [
        (Country::France, Case::Fine, None),
        (Country::France, Case::Request, None),
        (Country::Italy, Case::Fine, None),
        (Country::Italy, Case::PrivateOnly, Some(Insurance::Private)),
    ] {
        let doctolib = abroad(country, case).await;
        let (client, account) = (doctolib.server.client(), doctolib.account());
        let reservation = account.reserve(&client, &order).await.unwrap();
        assert_eq!(reservation.plan.insurance, insurance);
        let own = account.confirm(reservation).await.unwrap();
        let id = own.id.unwrap();
        account.cancel(&id, "cannot_attend", "Danke").await.unwrap();
        assert!(!doctolib.state().1);
    }

    // The patient has to choose between public and private care.
    let doctolib = abroad(Country::Italy, Case::Either).await;
    let (client, account) = (doctolib.server.client(), doctolib.account());
    let error = account.reserve(&client, &order).await.unwrap_err();
    assert_eq!(error.status(), "needs_website");
    let insured = self::order();
    let error = account.reserve(&client, &insured).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    assert_eq!(doctolib.state(), (false, false, 0));
}

#[tokio::test]
async fn reports_whether_it_was_booked() {
    for (case, status, state) in [
        (Case::Lost, "", (false, true, 1)),
        (Case::LostBefore, "outcome_unknown", (true, false, 1)),
        (Case::Hidden, "outcome_unknown", (true, false, 1)),
        (Case::Empty, "outcome_unknown", (true, false, 1)),
        (Case::Silent, "outcome_unknown", (false, true, 1)),
        (Case::RefusedAtTheEnd, "needs_website", (false, false, 1)),
        (Case::Step, "needs_website", (false, false, 1)),
        (Case::Blocked, "not_released", (true, false, 1)),
        (Case::Stuck, "", (false, true, 1)),
    ] {
        let doctolib = Doctolib::start(case).await;
        let account = doctolib.account();
        let client = doctolib.server.client();
        let reservation = account.reserve(&client, &order()).await.unwrap();
        let result = account.confirm(reservation).await;
        let error = result.err().map_or("", |error| error.status());
        // It is never confirmed twice.
        assert_eq!((error, doctolib.state()), (status, state));
    }
}

#[tokio::test]
async fn reports_the_practice_offering_the_slot() {
    let mut order = order();
    order.url = "/x/erika-muster".to_owned();
    let doctolib = Doctolib::start(Case::TwoPlaces).await;
    let client = doctolib.server.client();
    let reservation = doctolib.account().reserve(&client, &order).await.unwrap();
    let street = reservation.plan.address.street;
    assert_eq!(street.as_deref(), Some("Musterweg 1"));

    let doctolib = Doctolib::start(Case::SameTime).await;
    let client = doctolib.server.client();
    let error = doctolib.account().reserve(&client, &order).await;
    let error = error.unwrap_err().to_string();
    assert!(error.contains("?pid=practice-"), "{error}");
    assert_eq!(doctolib.state(), (false, false, 0));
}

#[tokio::test]
async fn checks_the_insurance_in_the_account() {
    let doctolib = Doctolib::start(Case::PublicOnly).await;
    let (client, account) = (doctolib.server.client(), doctolib.account());
    let mut order = order();
    order.insurance = None;
    order.person = Some("Mia".to_owned());
    let error = account.reserve(&client, &order).await.unwrap_err();
    assert!(
        error.to_string().contains("insurance in your account"),
        "{error}"
    );
    assert_eq!(doctolib.state(), (false, false, 0));
}

#[tokio::test]
async fn never_confirms_another_reservation() {
    let doctolib = Doctolib::start(Case::Fine).await;
    let (client, account) = (doctolib.server.client(), doctolib.account());
    let first = account.reserve(&client, &order()).await.unwrap();
    account.release().await.unwrap();
    let second = account.reserve(&client, &order()).await.unwrap();
    let error = account.confirm(first).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    // The newer reservation is still there.
    assert_eq!(doctolib.state(), (true, false, 0));

    // A reservation from another account isn't confirmed either.
    let elsewhere = Doctolib::start(Case::Fine).await;
    let client = elsewhere.server.client();
    let foreign = elsewhere.account().reserve(&client, &order()).await;
    let error = account.confirm(foreign.unwrap()).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    assert_eq!(doctolib.state(), (true, false, 0));
    account.confirm(second).await.unwrap();
}

#[tokio::test]
async fn confirms_only_in_the_same_session() {
    let doctolib = Doctolib::start(Case::Fine).await;
    let client = doctolib.server.client();
    let reservation = doctolib.account().reserve(&client, &order()).await;
    let other = doctolib.account();
    let result = other.confirm(reservation.unwrap()).await;
    assert_eq!(result.unwrap_err().status(), "invalid_input");
    // Leaves drafts alone that it didn't create.
    other.release().await.unwrap();
    assert_eq!(doctolib.state(), (true, false, 0));
}

#[tokio::test]
async fn reports_a_draft_it_cannot_discard() {
    for case in [Case::Stuck, Case::Unsure, Case::Page] {
        let doctolib = Doctolib::start(case).await;
        let account = doctolib.account();
        let client = doctolib.server.client();
        account.reserve(&client, &order()).await.unwrap();
        // The user can try again.
        for _ in 0..2 {
            let error = account.release().await.unwrap_err();
            assert_eq!(error.status(), "not_released");
        }
    }
}

#[tokio::test]
async fn reports_whether_a_failed_reservation_is_still_open() {
    let doctolib = Doctolib::start(Case::StuckQuestion).await;
    let client = doctolib.server.client();
    let error = doctolib.account().reserve(&client, &order()).await;
    let error = error.unwrap_err();
    assert_eq!(error.status(), "not_released");
    let error = error.to_string();
    assert!(
        error.contains("has questions") && error.contains("still be reserved"),
        "{error}"
    );
}

#[tokio::test]
async fn rejects_orders_it_cannot_book() {
    let doctolib = Doctolib::start(Case::Fine).await;
    let (client, account) = (doctolib.server.client(), doctolib.account());
    let reserve = async |change: &dyn Fn(&mut Order)| {
        let mut order = order();
        change(&mut order);
        account.reserve(&client, &order).await.unwrap_err()
    };
    let error = reserve(&|order| order.start = "tomorrow".to_owned()).await;
    assert_eq!(error.status(), "invalid_input");
    let error = reserve(&|order| order.url = "https://www.doctolib.fr/x/y".to_owned()).await;
    assert_eq!(error.status(), "invalid_input");
    let error = reserve(&|order| order.person = Some("Max".to_owned())).await;
    assert_eq!(error.status(), "invalid_input");
    let error = reserve(&|order| order.start = "2099-01-20 09:30".to_owned()).await;
    assert!(matches!(&error, Error::SlotTaken { candidates } if candidates.len() == 2));
    assert_eq!(error.body().candidates[0], TIME);
    let before = doctolib.server.count();
    let french = client.for_country(Country::France).unwrap();
    let error = account.reserve(&french, &order()).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    assert_eq!(doctolib.server.count(), before);
    assert_eq!(doctolib.state(), (false, false, 0));
}

#[tokio::test]
async fn cancels_an_appointment() {
    for (case, status) in [
        (Case::Fine, ""),
        // The list shows that it worked.
        (Case::Lost, ""),
        (Case::Kept, "not_canceled"),
        (Case::Lasting, "outcome_unknown"),
        (Case::Partial, "outcome_unknown"),
        (Case::Blocked, "blocked"),
    ] {
        let doctolib = Doctolib::start(case).await;
        let account = doctolib.account();
        doctolib.state.lock().unwrap().booked = true;
        let own = account.appointment("a-1").await.unwrap();
        assert_eq!(own.start, "2099-01-20T08:00:00Z");
        let result = account.cancel("a-1", "cannot_attend", "Danke").await;
        assert_eq!(result.err().map_or("", |error| error.status()), status);
    }
    let doctolib = Doctolib::start(Case::Silent).await;
    let account = doctolib.account();
    doctolib.state.lock().unwrap().confirmed = 1;
    let error = account
        .cancel("a-1", "cannot_attend", "")
        .await
        .unwrap_err();
    assert_eq!(error.status(), "outcome_unknown");

    let doctolib = Doctolib::start(Case::Fine).await;
    let account = doctolib.account();
    let error = account.appointment("a-2").await.unwrap_err();
    assert_eq!(error.status(), "not_found");
    // The start time is enough, in Doctolib's format or as a person would type
    // it.
    doctolib.state.lock().unwrap().booked = true;
    for which in ["2099-01-20 08:00", " 2099-01-20T08:00:00Z", "a-1"] {
        let own = account.appointment(which).await.unwrap();
        assert_eq!(own.id.as_deref(), Some("a-1"));
    }
    let doctolib = Doctolib::start(Case::Twice).await;
    doctolib.state.lock().unwrap().booked = true;
    let error = doctolib.account().appointment("2099-01-20 08:00").await;
    assert_eq!(error.unwrap_err().status(), "invalid_input");
    let error = account.cancel("a-1", "other", &"x".repeat(161)).await;
    assert_eq!(error.unwrap_err().status(), "invalid_input");
    for (id, reason) in [
        ("a-1", "bored"),
        ("../x", "cannot_attend"),
        ("", "cannot_attend"),
    ] {
        let error = account.cancel(id, reason, "").await.unwrap_err();
        assert_eq!(error.status(), "invalid_input");
    }
}
