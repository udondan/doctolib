//! Free appointments, with answers written by hand.

mod common;

use std::time::Duration;

use axum::Json;
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse as _, Response};
use common::Server;
use doctolib_core::{
    Age, Client, Country, Error, Gender, Hours, Insurance, SearchQuery, SlotsQuery, Wanted, Weekday,
};
use jiff::civil::{Date, date};
use serde_json::{Value, json};

const DAY: Date = date(2027, 1, 20);
/// A day in the future, whenever the tests run.
const FAR: Date = date(2099, 1, 20);

fn answer(parts: &Parts, body: &str) -> Response {
    let query = parts.uri.query().unwrap_or_default();
    Json(match parts.uri.path() {
        "/search" => json!([{
            "name": "Musterstadt", "display_name": "Musterstadt", "lat": "50.1", "lon": "8.1",
            "boundingbox": ["50.0", "50.2", "8.0", "8.2"],
        }]),
        "/patient-health-search/api/v1/autocomplete" => json!({
            "searchEntries": [{ "slug": "zahnmedizin", "name": "Zahnarzt" }], "profiles": [],
        }),
        "/patient-health-search/api/v1/hcp/search" => match within(body) {
            None => page(query),
            Some(days) => soon(days),
        },
        "/availabilities.json" => availabilities(query),
        _ if query.contains("profile_slug=praxis-6&") => {
            return StatusCode::NOT_FOUND.into_response();
        }
        _ if query.contains("profile_slug=praxis-3&") => two_calendars(3),
        _ if query.contains("profile_slug=praxis-5&") => two_calendars(9),
        _ if query.contains("profile_slug=praxis-9&") => two_calendars(9),
        _ => profile(),
    })
    .into_response()
}

/// The days within which a search wants an appointment.
fn within(body: &str) -> Option<i64> {
    let body: Value = serde_json::from_str(body).unwrap();
    let end = body["filters"]["availabilitiesBefore"].as_str()?;
    let end: jiff::Timestamp = end.parse().unwrap();
    let left = end.duration_since(jiff::Timestamp::now());
    Some((left.as_secs() + 60) / 86400)
}

/// Nobody has an appointment until tomorrow, one within 3 days, and two
/// within 14. Within 5 days there is one whose appointment is gone, and
/// within 6 two without an address.
fn soon(days: i64) -> Value {
    let nameless = |id| {
        let mut provider = provider(id);
        provider["link"] = Value::Null;
        provider
    };
    let providers = match days {
        1 => vec![],
        3 => vec![provider(2)],
        5 => vec![provider(4)],
        6 => vec![nameless(2), nameless(1), nameless(2)],
        7 => vec![provider(1), provider(2), nameless(2), provider(6)],
        8 => vec![provider(1), provider(4), both(3), both(9)],
        _ => vec![provider(2), provider(1)],
    };
    json!({ "total": providers.len(), "healthcareProviders": providers })
}

fn provider(id: u64) -> Value {
    json!({
        "name": format!("Praxis {id}"), "gender": if id == 1 { "male" } else { "female" },
        "references": { "practiceId": 3 },
        // Each is 11 km farther to the north.
        "location": { "lat": 50.1 + 0.1 * f64::from(u32::try_from(id).unwrap()), "lng": 8.1 },
        "regulationSector": (id == 5).then_some("nur_privat_versichert_oder_selbstzahler"),
        "link": format!("/x/praxis-{id}"),
        "matchedVisitMotive": { "visitMotiveId": id, "name": "Kontrolle", "agendaIds": [id] },
    })
}

/// A practitioner with an open calendar, and one closed to new patients.
fn both(id: u64) -> Value {
    let mut provider = provider(id);
    provider["matchedVisitMotive"]["agendaIds"] = json!([12, 13]);
    provider
}

fn two_calendars(id: u64) -> Value {
    json!({ "data": {
        "profile": {}, "places": [],
        "visit_motives": [{
            "id": id, "name": "Zwei Kalender",
            "new_patient_restrictions": [{ "insurance_sector": "all", "agenda_ids": [13] }],
            "age_referral_restrictions": [{
                "insurance_sector": "all", "agenda_ids": [12],
                "age": { "operator": "gt", "age": 18, "unit": "years" },
            }],
        }],
        "agendas": [
            { "id": 12, "practice_id": 3, "visit_motive_ids": [id] },
            { "id": 13, "practice_id": 3, "visit_motive_ids": [id] },
        ],
    } })
}

/// Three pages with practitioners, then an empty one, although there are more.
fn page(query: &str) -> Value {
    let providers = match query {
        "page=0" => json!([provider(1), provider(2), { "name": "Ohne Termine" }]),
        "page=1" => json!([provider(4), provider(5)]),
        // Its profile is gone.
        "page=2" => json!([provider(6)]),
        _ => json!([]),
    };
    json!({ "total": 9, "healthcareProviders": providers })
}

/// Whether a request asks for one of the fixed days, not for today.
fn fixed(query: &str) -> bool {
    [DAY, FAR]
        .iter()
        .any(|day| query.contains(&day.to_string()))
}

fn availabilities(query: &str) -> Value {
    let day = |slots: Value| json!({ "date": "2027-01-20", "slots": slots });
    if query.contains("visit_motive_ids=1&") {
        json!({ "availabilities": [day(json!([])), day(json!([]))],
            "next_slot": "2099-01-25T09:00:00.000+01:00" })
    } else if query.contains("visit_motive_ids=2&") && !fixed(query) {
        let time = jiff::Timestamp::now() + Duration::from_hours(48);
        json!({ "availabilities": [day(json!([time.to_string()]))] })
    } else if query.contains("visit_motive_ids=2&") {
        json!({ "availabilities": [
            day(json!(["2027-01-20T09:00:00.000+01:00", "2027-01-20T10:00:00.000+01:00"])),
            day(json!([{ "start_date": "2027-01-21T09:00:00.000+01:00", "steps": [] }])),
        ] })
    } else if query.contains("agenda_ids=12-13&") {
        json!({ "availabilities": [], "next_slot": "2099-01-21T09:00:00.000+01:00" })
    } else if query.contains("visit_motive_ids=3&") {
        json!({ "availabilities": [], "next_slot": "2099-01-27T09:00:00.000+01:00" })
    } else if query.contains("visit_motive_ids=6&") {
        json!({ "availabilities": [], "next_slot": "2099-01-26T09:00:00.000+01:00" })
    } else if query.contains("visit_motive_ids=5&") {
        json!({ "availabilities": [], "next_slot": "soon" })
    } else {
        json!({ "availabilities": [], "reason": "not_opened_availability" })
    }
}

fn profile() -> Value {
    let motive = |id: u64, name: &str, insurance: &str| json!({ "id": id, "name": name, "configurations": [{ "insurance": insurance }] });
    json!({ "data": {
        "profile": { "name_with_title": "Dr. Erika Muster" }, "places": [],
        "visit_motives": [
            { "id": 1, "name": "Kontrolle", "configurations": [{ "insurance": "public" }],
                "new_patient_restrictions": [{ "insurance_sector": "public", "agenda_ids": [] }] },
            motive(2, "Kontrolle mit Reinigung", "private"),
            { "id": 4, "name": "Beratung" },
        ],
        "agendas": [
            { "id": 10, "practice_id": 3, "visit_motive_ids": [1, 2] },
            { "id": 11, "practice_id": 7, "visit_motive_ids": [2, 4] },
        ],
    } })
}

fn slots(url: &str, reason: Option<&str>) -> SlotsQuery {
    SlotsQuery {
        url: url.to_owned(),
        reason: reason.map(str::to_owned),
        from: Some(DAY),
        days: 1,
        ..SlotsQuery::default()
    }
}

fn wanted(insurance: Option<Insurance>, new_patient: bool) -> Wanted {
    Wanted {
        insurance,
        new_patient,
        ..Wanted::default()
    }
}

fn dentists() -> SearchQuery {
    SearchQuery {
        speciality: "Zahnarzt".to_owned(),
        place: "Musterstadt".to_owned(),
        ..SearchQuery::default()
    }
}

/// The query of the last request.
fn last(server: &Server) -> String {
    let requests = server.requests.lock().unwrap();
    requests.last().unwrap().0.uri.query().unwrap().to_owned()
}

/// The numbers of the kinds of appointments an error offers, and its status.
async fn offered(client: &Client, query: &SlotsQuery) -> (String, Vec<String>) {
    let body = client.slots(query).await.unwrap_err().body();
    let ids = body.candidates.iter();
    let ids = ids.map(|c| c.split(' ').next().unwrap().to_owned());
    (body.status, ids.collect())
}

#[tokio::test]
async fn lists_the_free_times() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = slots("/x/erika-muster", Some("reinigung"));
    let found = client.slots(&query).await.unwrap();
    assert_eq!(found.name, "Dr. Erika Muster");
    assert_eq!(found.visit_reason.id, 2);
    // Doctolib answers with at least two days; only one was asked for.
    assert_eq!(found.slots.len(), 2);
    let next = "2027-01-21T09:00:00.000+01:00";
    assert_eq!(found.next_slot.as_deref(), Some(next));
    assert!(!found.not_yet_open);
    assert_eq!(
        last(&server),
        "start_date=2027-01-20&visit_motive_ids=2&agenda_ids=10-11&practice_ids=3-7&limit=2"
    );
    query.days = 2;
    query.insurance = Some(Insurance::Private);
    let found = client.slots(&query).await.unwrap();
    assert_eq!(found.slots[2], next);
    assert_eq!(found.next_slot, None);
    assert!(last(&server).ends_with("&insurance_sector=private"));

    let found = client.slots(&slots("/x/erika-muster", Some("4"))).await;
    assert!(found.unwrap().not_yet_open);
}

#[tokio::test]
async fn starts_today() {
    let server = Server::start(answer).await;
    let mut query = slots("/x/erika-muster", Some("1"));
    query.from = None;
    let found = server.client().slots(&query).await.unwrap();
    let zone = jiff::tz::TimeZone::get("Europe/Berlin").unwrap();
    let today = || zone.to_datetime(jiff::Timestamp::now()).date();
    assert!(found.from == today() || found.from.tomorrow().unwrap() == today());
    assert!(found.next_slot.is_some());
}

#[tokio::test]
async fn chooses_the_kind_of_appointment() {
    let server = Server::start(answer).await;
    let client = server.client();
    let offers = |status: &str, ids: &[&str]| {
        let ids = ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        (status.to_owned(), ids)
    };
    let mut query = slots("/x/erika-muster", None);
    let all = offers("ambiguous_reason", &["1", "2", "4"]);
    assert_eq!(offered(&client, &query).await, all);
    query.reason = Some("kontr".to_owned());
    let several = offers("ambiguous_reason", &["1", "2"]);
    assert_eq!(offered(&client, &query).await, several);
    query.reason = Some("Röntgen".to_owned());
    let none = offers("unknown_reason", &["1", "2", "4"]);
    assert_eq!(offered(&client, &query).await, none);

    // The whole name wins over a part of another one.
    query.reason = Some("kontrolle".to_owned());
    assert_eq!(client.slots(&query).await.unwrap().visit_reason.id, 1);

    // Only what fits the insurance; one kind does not name any.
    query.reason = None;
    query.insurance = Some(Insurance::Public);
    let public = offers("ambiguous_reason", &["1", "4"]);
    assert_eq!(offered(&client, &query).await, public);

    // Only what the practice of the address offers.
    query.url = "/x/erika-muster?pid=practice-3&x=1".to_owned();
    assert_eq!(client.slots(&query).await.unwrap().visit_reason.id, 1);
    assert!(last(&server).contains("&practice_ids=3&"));
}

#[tokio::test]
async fn finds_the_earliest_appointments() {
    let server = Server::start(answer).await;
    let client = server.client();
    let found = client
        .earliest(&dentists(), 3, Some(FAR), &wanted(None, false))
        .await
        .unwrap();
    assert_eq!((found.total, found.checked), (9, 3));
    // The third one is nowhere.
    assert_eq!(found.reach, Some(22.2));
    let shown = found.appointments.iter();
    let shown: Vec<_> = shown
        .map(|a| (&*a.practitioner.name, &a.time[..10]))
        .collect();
    assert_eq!(
        shown,
        [("Praxis 2", "2027-01-20"), ("Praxis 1", "2099-01-25")]
    );

    assert_eq!((found.within, found.complete), (None, false));

    // The next page has one without appointments and one with a broken time.
    let found = client
        .earliest(&dentists(), 4, Some(FAR), &wanted(None, false))
        .await
        .unwrap();
    assert_eq!((found.checked, found.appointments.len()), (4, 2));
    let error = client
        .earliest(&dentists(), 9, Some(FAR), &wanted(None, false))
        .await;
    let error = error.unwrap_err();
    assert!(matches!(error, Error::UnexpectedAnswer { .. }), "{error}");
}

#[tokio::test]
async fn starts_with_those_who_have_an_appointment_soon() {
    let server = Server::start(answer).await;
    let client = server.client();
    let windows = || {
        let requests = server.requests.lock().unwrap();
        let searches = requests
            .iter()
            .filter(|(parts, _)| parts.uri.path().ends_with("/hcp/search"));
        searches.map(|(_, body)| within(body)).collect::<Vec<_>>()
    };
    // The one within 3 days is enough, and nobody is earlier.
    let found = client
        .earliest(&dentists(), 1, None, &wanted(None, false))
        .await
        .unwrap();
    assert_eq!(found.appointments[0].practitioner.name, "Praxis 2");
    assert_eq!((found.checked, found.total), (1, 1));
    assert_eq!((found.within, found.complete), (Some(3), true));
    assert_eq!(windows(), [Some(1), Some(3)]);

    // Later windows add others, but nobody twice.
    let found = client
        .earliest(&dentists(), 3, None, &wanted(None, false))
        .await
        .unwrap();
    let names: Vec<_> = found
        .appointments
        .iter()
        .map(|a| &*a.practitioner.name)
        .collect();
    assert_eq!(names, ["Praxis 2", "Praxis 1"]);
    assert_eq!((found.checked, found.total), (3, 9));
    assert_eq!((found.within, found.complete), (None, true));

    // The user can choose the window.
    let mut query = dentists();
    query.within = Some(14);
    let found = client
        .earliest(&query, 1, None, &wanted(None, false))
        .await
        .unwrap();
    assert_eq!((found.checked, found.total), (1, 2));
    assert_eq!((found.within, found.complete), (Some(14), false));
    query.within = Some(1);
    let found = client
        .earliest(&query, 5, None, &wanted(None, false))
        .await
        .unwrap();
    assert_eq!((found.checked, found.complete), (0, true));
    // An appointment that is gone proves nothing.
    query.within = Some(5);
    let found = client
        .earliest(&query, 5, None, &wanted(None, false))
        .await
        .unwrap();
    assert_eq!((found.checked, found.complete), (1, false));
    // Without an address, the calendars tell them apart.
    query.within = Some(6);
    let found = client
        .earliest(&query, 5, None, &wanted(None, false))
        .await
        .unwrap();
    assert_eq!((found.checked, found.complete), (2, true));
    for days in [0, 61] {
        query.within = Some(days);
        let error = client
            .earliest(&query, 1, None, &wanted(None, false))
            .await
            .unwrap_err();
        assert_eq!(error.status(), "invalid_input");
    }
}

#[tokio::test]
async fn reads_on_until_enough_have_the_gender() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = dentists();
    query.gender = Some(Gender::Male);
    // Only a woman has an appointment within 3 days. The man is in the next
    // window, and nobody else can be earlier.
    let found = client
        .earliest(&query, 1, None, &wanted(None, false))
        .await
        .unwrap();
    let names = found.appointments.iter().map(|a| &*a.practitioner.name);
    assert_eq!(names.collect::<Vec<_>>(), ["Praxis 1"]);
    assert_eq!(found.gender, Some(Gender::Male));
    assert_eq!((found.checked, found.within), (1, Some(14)));

    // The second page has two more women.
    query.gender = Some(Gender::Female);
    let found = client
        .earliest(&query, 2, Some(FAR), &wanted(None, false))
        .await
        .unwrap();
    assert_eq!(found.checked, 2);
}

#[tokio::test]
async fn stops_when_everybody_else_is_too_far_away() {
    let server = Server::start(answer).await;
    let mut query = dentists();
    query.radius = Some(12);
    let wanted = wanted(None, false);
    let client = server.client();
    let found = client.earliest(&query, 9, Some(FAR), &wanted);
    let found = found.await.unwrap();
    assert_eq!((found.checked, found.radius), (1, Some(12)));
    assert_eq!(found.appointments[0].practitioner.distance, Some(11.1));
    assert!(found.complete);
    // The second page is too far away, so there is no third one.
    let requests = server.requests.lock().unwrap();
    let mut queries = requests.iter().filter_map(|(parts, _)| parts.uri.query());
    assert!(queries.all(|query| query != "page=2"));
}

#[tokio::test]
async fn spends_no_requests_on_blocked_profiles() {
    let server = Server::start(answer).await;
    let mut query = dentists();
    query.blocked = vec!["praxis-2".to_owned()];
    // The only one within 3 days is blocked, and comes again within 14.
    let wanted = wanted(None, false);
    let found = server.client().earliest(&query, 1, None, &wanted).await;
    let found = found.unwrap();
    assert_eq!((found.checked, found.blocked), (1, 1));
    assert_eq!(found.appointments[0].practitioner.name, "Praxis 1");
    let requests = server.requests.lock().unwrap();
    let mut queries = requests.iter().filter_map(|(parts, _)| parts.uri.query());
    assert!(queries.all(|query| !query.contains("visit_motive_ids=2&")));
}

#[tokio::test]
async fn finds_kinds_of_appointments_by_name() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = dentists();
    query.within = Some(8);
    let public = Some(Insurance::Public);
    let find = async |query: &SearchQuery, reasons: &[&str], insurance, new_patient| {
        let wanted = Wanted {
            reasons: reasons.iter().map(|&name| name.to_owned()).collect(),
            insurance,
            new_patient,
            ..Wanted::default()
        };
        client.earliest(query, 9, Some(DAY), &wanted).await.unwrap()
    };
    // Three have the same profile, whatever Doctolib picked. The earlier one
    // of two kinds counts.
    query.within = None;
    let found = find(&query, &["reinigung", "KONTROLLE"], None, false).await;
    let kinds = found.appointments.iter();
    let kinds: Vec<_> = kinds
        .map(|a| a.practitioner.visit_reason.as_ref().unwrap().id)
        .collect();
    assert_eq!(kinds, [2, 2, 2]);
    assert_eq!(found.reasons, ["reinigung", "KONTROLLE"]);
    // Two have no page, and one no such kind.
    assert_eq!((found.checked, found.left_out), (6, 3));

    // Whole words only, and nothing free is not left out.
    assert_eq!(find(&query, &["kontroll"], None, false).await.left_out, 6);
    let found = find(&query, &["Kalender"], None, true).await;
    assert_eq!((found.appointments.len(), found.left_out), (0, 5));
    // It names no insurance, and the search says that it is private.
    let found = find(&query, &["Kalender"], public, true).await;
    assert_eq!(found.left_out, 6);

    query.within = Some(u32::MAX);
    let wanted = Wanted {
        reasons: vec!["Kontrolle".to_owned()],
        ..Wanted::default()
    };
    let error = client.earliest(&query, 9, None, &wanted).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");

    // Doctolib does not know these kinds, so the window is checked here.
    query.within = Some(60);
    let found = find(&query, &["Kontrolle mit"], None, false).await;
    assert_eq!(found.within, None);
    let last = jiff::Timestamp::now() + Duration::from_hours(24 * 60);
    let soon = "2027-01-20T09:00:00+01:00"
        .parse::<jiff::Timestamp>()
        .unwrap()
        <= last;
    assert_eq!(found.appointments.is_empty(), !soon);
}

#[tokio::test]
async fn offers_new_patients_only_what_they_can_book() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = slots("/x/erika-muster", None);
    query.new_patient = true;
    query.insurance = Some(Insurance::Public);
    // The check-up is closed to new patients with public insurance.
    assert_eq!(client.slots(&query).await.unwrap().visit_reason.id, 4);
    query.insurance = None;
    // Nobody else can book the check-up, so it is closed to all of them.
    let (status, ids) = offered(&client, &query).await;
    assert_eq!(
        (&*status, ids),
        ("ambiguous_reason", vec!["2".into(), "4".into()])
    );

    let mut query = dentists();
    query.within = Some(8);
    let public = wanted(Some(Insurance::Public), true);
    let found = client.earliest(&query, 5, Some(FAR), &public);
    let found = found.await.unwrap();
    // The first time was in the closed calendar.
    let shown = found.appointments.iter();
    let shown: Vec<_> = shown
        .map(|a| (&*a.practitioner.name, &a.time[..10]))
        .collect();
    assert_eq!(shown, [("Praxis 3", "2099-01-27")]);
    // One is closed, and one has nothing in the open calendar.
    assert_eq!((found.checked, found.left_out), (4, 2));
    assert!(found.new_patient);
}

#[tokio::test]
async fn offers_only_what_fits_the_age() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = slots("/x/praxis-3", None);
    for (age, calendars) in [("18", "agenda_ids=12-13&"), ("19", "agenda_ids=13&")] {
        query.age = Age::parse(age);
        client.slots(&query).await.unwrap();
        assert!(last(&server).contains(calendars), "{age}");
    }
    let mut query = dentists();
    query.within = Some(8);
    // Only one of the calendars is for adults.
    for (age, asks) in [("6", false), ("40", true)] {
        let wanted = Wanted {
            age: Age::parse(age),
            ..Wanted::default()
        };
        let found = client.earliest(&query, 5, Some(FAR), &wanted).await;
        assert_eq!(found.unwrap().age, Some(format!("{age} years")));
        let requests = server.requests.lock().unwrap();
        let mut queries = requests.iter().filter_map(|(parts, _)| parts.uri.query());
        let adults = |query: &str| {
            query.contains("start_date=2099") && query.contains("visit_motive_ids=3&agenda_ids=13&")
        };
        assert_eq!(queries.any(adults), asks, "{age}");
    }
}

#[tokio::test]
async fn leaves_out_appointments_for_another_insurance() {
    let server = Server::start(answer).await;
    let client = server.client();
    let mut query = dentists();
    query.within = Some(7);
    for (insurance, name) in [
        (Insurance::Public, "Praxis 1"),
        (Insurance::Private, "Praxis 2"),
    ] {
        let wanted = wanted(Some(insurance), false);
        let found = client.earliest(&query, 5, Some(FAR), &wanted);
        let found = found.await.unwrap();
        let names = found.appointments.iter().map(|a| &*a.practitioner.name);
        assert_eq!(names.collect::<Vec<_>>(), [name]);
        // Without a profile, nobody knows.
        assert_eq!((found.checked, found.left_out), (4, 3));
        assert_eq!(found.insurance, Some(insurance));
    }
    let requests = server.requests.lock().unwrap();
    let mut queries = requests.iter().filter_map(|(parts, _)| parts.uri.query());
    assert!(queries.any(|query| query.ends_with("&insurance_sector=public")));
}

#[tokio::test]
async fn knows_the_insurances_of_germany_only() {
    let server = Server::start(answer).await;
    let italian = server.client().for_country(Country::Italy).unwrap();
    let mut query = slots("/x/erika-muster", Some("1"));
    query.insurance = Some(Insurance::Public);
    let error = italian.slots(&query).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    let dentists = dentists();
    let wanted = wanted(query.insurance, false);
    let error = italian.earliest(&dentists, 1, None, &wanted);
    assert_eq!(error.await.unwrap_err().status(), "invalid_input");
    query.insurance = None;
    italian.slots(&query).await.unwrap();
    let requests = server.requests.lock().unwrap();
    let profile = requests[0].0.uri.to_string();
    assert!(profile.ends_with("&locale=it"), "{profile}");
}

/// A practice that is free on the first day, then on the 41st and on the 45th,
/// and opens no further days.
fn over_months(parts: &Parts, _: &str) -> Response {
    let query = parts.uri.query().unwrap_or_default();
    if parts.uri.path() != "/availabilities.json" {
        let mut profile = profile();
        profile["data"]["profile"]["bookable_on_request_enabled"] = json!(false);
        return Json(profile).into_response();
    }
    let start = query.split("start_date=").nth(1).unwrap();
    let start: Date = start[..10].parse().unwrap();
    let limit = query.split("limit=").nth(1).unwrap();
    let limit: i32 = limit.split('&').next().unwrap().parse().unwrap();
    let free = [0, 40, 44].map(|days| DAY.checked_add(jiff::Span::new().days(days)).unwrap());
    let time = |day: &Date| format!("{day}T09:00:00.000+01:00");
    let end = start.checked_add(jiff::Span::new().days(limit)).unwrap();
    let mut days: Vec<Value> = Vec::new();
    for day in start
        .series(jiff::Span::new().days(1))
        .take_while(|day| *day < end)
    {
        let slots: Vec<String> = free.iter().filter(|free| **free == day).map(time).collect();
        days.push(json!({ "date": day.to_string(), "slots": slots }));
    }
    let empty = !free.iter().any(|day| (start..end).contains(day));
    let next = free.iter().find(|day| **day >= end).filter(|_| empty);
    let reason = (empty && next.is_none()).then_some("not_opened_availability");
    Json(json!({ "availabilities": days, "next_slot": next.map(time), "reason": reason }))
        .into_response()
}

#[tokio::test]
async fn lists_months_and_skips_empty_weeks() {
    let server = Server::start(over_months).await;
    let list = async |days| {
        let mut query = slots("/x/erika-muster", Some("Kontrolle"));
        query.days = days;
        let before = server.count();
        let found = server.client().slots(&query).await.unwrap();
        let free = found.slots.iter().map(|time| time[..10].to_owned());
        let next = found.next_slot.map(|time| time[..10].to_owned());
        // The first request is for the profile.
        let requests = server.count() - before - 1;
        (free.collect::<Vec<_>>(), next, found.not_yet_open, requests)
    };
    let (first, second, third) = ("2027-01-20", "2027-03-01", "2027-03-05");
    let days = |days: &[&str]| days.iter().map(ToString::to_string).collect::<Vec<_>>();
    // The second request is for days 16 to 30, which name the next one.
    let next = Some(second.to_owned());
    assert_eq!(list(30).await, (days(&[first]), next, false, 2));
    assert_eq!(list(41).await, (days(&[first, second]), None, false, 3));
    // The days after the last one are not open, so nobody asks further.
    let all = days(&[first, second, third]);
    assert_eq!(list(180).await, (all, None, false, 4));
}

/// Like [`over_months`], for everybody at a place.
fn months_at_a_place(parts: &Parts, body: &str) -> Response {
    if parts.uri.path() == "/availabilities.json" {
        over_months(parts, body)
    } else {
        answer(parts, body)
    }
}

#[tokio::test]
async fn finds_the_earliest_when_the_user_has_time() {
    let server = Server::start(months_at_a_place).await;
    let find = async |weekday, within| {
        let hours = Hours {
            weekdays: vec![weekday],
            ..Hours::default()
        };
        let wanted = Wanted {
            hours,
            ..Wanted::default()
        };
        let query = SearchQuery {
            within,
            ..dentists()
        };
        let client = server.client();
        let found = client.earliest(&query, 1, Some(DAY), &wanted).await;
        let found = found.unwrap();
        let first = found.appointments.first();
        let first = first.map(|first| first.time[..10].to_owned());
        (first, found.until.unwrap().to_string())
    };
    // The first one is on a Wednesday, and the next ones after empty weeks.
    let end = "2027-03-20".to_owned();
    for (weekday, day) in [
        (Weekday::Wed, "2027-01-20"),
        (Weekday::Mon, "2027-03-01"),
        (Weekday::Fri, "2027-03-05"),
    ] {
        assert_eq!(find(weekday, None).await, (Some(day.into()), end.clone()));
    }
    assert_eq!(find(Weekday::Sat, None).await, (None, end));
    // The next one is later than asked for.
    let few = find(Weekday::Mon, Some(8)).await;
    assert_eq!(few, (None, "2027-01-28".to_owned()));
}

/// Everybody is free in 23 hours, which is on the next day.
fn tomorrow(parts: &Parts, body: &str) -> Response {
    if parts.uri.path() != "/availabilities.json" {
        return answer(parts, body);
    }
    let query = parts.uri.query().unwrap();
    let start: Date = query["start_date=".len()..][..10].parse().unwrap();
    let time = jiff::Timestamp::now() + Duration::from_hours(23);
    let time = time.in_tz("Europe/Berlin").unwrap();
    let days = start.series(jiff::Span::new().days(1)).take(2).map(|day| {
        let slots = (day == time.date()).then(|| time.strftime("%FT%T%:z").to_string());
        json!({ "date": day.to_string(), "slots": slots.as_slice() })
    });
    let days: Vec<Value> = days.collect();
    Json(json!({ "availabilities": days })).into_response()
}

#[tokio::test]
async fn looks_until_the_end_of_the_last_day() {
    let server = Server::start(tomorrow).await;
    let query = SearchQuery {
        within: Some(1),
        ..dentists()
    };
    let hours = Hours {
        after: Some(jiff::civil::time(0, 0, 0, 0)),
        ..Hours::default()
    };
    let wanted = Wanted {
        hours,
        ..Wanted::default()
    };
    let client = server.client();
    let first = client.earliest(&query, 9, None, &wanted).await.unwrap();
    // Nobody is found within a day in the search, so ask for kinds by name.
    assert_eq!(first.checked, 0);
    let wanted = Wanted {
        reasons: vec!["Kontrolle".to_owned()],
        ..wanted
    };
    let found = client.earliest(&query, 1, None, &wanted).await.unwrap();
    assert_eq!(found.appointments.len(), 1);
}

#[tokio::test]
async fn lists_only_when_the_user_has_time() {
    let server = Server::start(over_months).await;
    let mut query = slots("/x/erika-muster", Some("Kontrolle"));
    query.hours.weekdays = vec![Weekday::Mon];
    query.days = 30;
    let found = server.client().slots(&query).await.unwrap();
    // Nothing fits in these days, but the next one does.
    assert_eq!(found.slots.len(), 0);
    assert!(found.next_slot.unwrap().starts_with("2027-03-01"));
    assert_eq!(found.hours.unwrap().weekdays, [Weekday::Mon]);
    query.hours.weekdays = vec![Weekday::Fri];
    let found = server.client().slots(&query).await.unwrap();
    assert_eq!((found.slots.len(), found.next_slot), (0, None));
    query.hours.after = Some(jiff::civil::time(12, 0, 0, 0));
    query.hours.before = query.hours.after;
    let error = server.client().slots(&query).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
}

const FIRST: &str = "2099-01-21T09:00:00.000+01:00";
const SECOND: &str = "2099-01-22T09:00:00.000+01:00";

/// Somebody has a free time with a substitute and one on request. Those with
/// the second kind of appointment have only one on request.
fn on_request(parts: &Parts, body: &str) -> Response {
    if parts.uri.path() != "/availabilities.json" {
        return answer(parts, body);
    }
    let bookable = parts.uri.query().unwrap().contains("visit_motive_ids=1&");
    let slots = if bookable {
        json!([FIRST, SECOND])
    } else {
        json!([])
    };
    let others = json!({ "Dr. Max  Beispiel": { "slots": [SECOND, { "start_date": FIRST }] } });
    // For longer periods, there is one that can be booked, but much later.
    let long = parts.uri.query().unwrap().contains("limit=15") && !bookable;
    let next = long.then_some("2099-06-01T09:00:00.000+01:00");
    if parts.uri.query().unwrap().contains("start_date=2099-02-04") && bookable {
        // The second period, for hours that do not fit in the first one.
        return Json(json!({ "availabilities": [{ "slots": [LATE] }] })).into_response();
    }
    Json(json!({ "next_slot": next, "availabilities": [
        { "slots": [], "substitution": null, "appointment_request_slots": [DAY_BEFORE] },
        { "slots": slots, "substitution": others },
    ] }))
    .into_response()
}

const LATE: &str = "2099-02-10T11:00:00.000+01:00";
const DAY_BEFORE: &str = "2099-01-20T09:00:00.000+01:00";

#[tokio::test]
async fn names_substitutes_and_requests() {
    let server = Server::start(on_request).await;
    let client = server.client();
    let mut query = slots("/x/erika-muster", Some("Kontrolle"));
    query.from = Some(FAR);
    query.days = 2;
    let found = client.slots(&query).await.unwrap();
    assert_eq!(found.slots, [FIRST, SECOND]);
    assert_eq!(found.requests, [DAY_BEFORE]);
    let [other] = &found.substitutes[..] else {
        panic!("one substitute")
    };
    assert_eq!(
        (&*other.name, &other.slots),
        ("Dr. Max Beispiel", &found.slots)
    );

    // What can be booked goes first, although the other is earlier.
    for hours in [
        Hours::default(),
        Hours {
            after: Some(jiff::civil::time(8, 0, 0, 0)),
            ..Hours::default()
        },
    ] {
        let wanted = Wanted {
            hours,
            ..Wanted::default()
        };
        let found = client.earliest(&dentists(), 2, Some(FAR), &wanted).await;
        let found = found.unwrap().appointments;
        let shown = found
            .iter()
            .map(|one| (&*one.time, one.request, one.substitute.is_some()));
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [(DAY_BEFORE, true, false), (FIRST, false, true)]
        );
    }
}

#[tokio::test]
async fn looks_further_before_it_shows_a_request() {
    let server = Server::start(on_request).await;
    // On Tuesdays, the first period has only a request, and the second one a
    // time that can be booked.
    let hours = Hours {
        weekdays: vec![Weekday::Tue],
        ..Hours::default()
    };
    let mut wanted = Wanted {
        hours,
        ..Wanted::default()
    };
    let client = server.client();
    let first = async |wanted: &Wanted| {
        let mut query = dentists();
        query.radius = Some(12);
        let found = client.earliest(&query, 1, Some(FAR), wanted).await;
        let mut found = found.unwrap().appointments;
        found.pop().map(|one| (one.time, one.request))
    };
    assert_eq!(first(&wanted).await, Some((LATE.to_owned(), false)));
    // That is too late in the day here.
    wanted.hours.before = Some(jiff::civil::time(10, 0, 0, 0));
    assert_eq!(first(&wanted).await, Some((DAY_BEFORE.to_owned(), true)));
}

/// A practice with a time on request after three weeks, and one that can be
/// booked after six.
fn request_between(parts: &Parts, _: &str) -> Response {
    let query = parts.uri.query().unwrap_or_default();
    if parts.uri.path() != "/availabilities.json" {
        return Json(profile()).into_response();
    }
    let requests = if query.contains("start_date=2099-02-04") {
        json!([LATE])
    } else {
        json!([])
    };
    let days = json!([{ "slots": [], "appointment_request_slots": requests }]);
    let next = "2099-03-03T09:00:00.000+01:00";
    Json(json!({ "next_slot": next, "availabilities": days })).into_response()
}

#[tokio::test]
async fn lists_requests_before_the_next_bookable_time() {
    let server = Server::start(request_between).await;
    let mut query = slots("/x/erika-muster", Some("Kontrolle"));
    query.from = Some(FAR);
    query.days = 40;
    let found = server.client().slots(&query).await.unwrap();
    assert_eq!(found.requests, [LATE]);
}

/// Everybody has only a time on request, after three weeks.
fn request_later(parts: &Parts, body: &str) -> Response {
    if parts.uri.path() != "/availabilities.json" {
        return answer(parts, body);
    }
    let query = parts.uri.query().unwrap_or_default();
    let requests = if query.contains("start_date=2099-02-04") {
        json!([LATE])
    } else {
        json!([])
    };
    let days = json!([{ "slots": [], "appointment_request_slots": requests }]);
    Json(json!({ "next_slot": null, "availabilities": days })).into_response()
}

#[tokio::test]
async fn finds_a_request_after_the_first_days() {
    let server = Server::start(request_later).await;
    let wanted = Wanted {
        reasons: vec!["Kontrolle".to_owned()],
        ..Wanted::default()
    };
    let found = server.client();
    let found = found.earliest(&dentists(), 1, Some(FAR), &wanted).await;
    let first = &found.unwrap().appointments[0];
    assert_eq!((&*first.time, first.request), (LATE, true));
}

/// Everybody has a time on request tomorrow, and one that can be booked after
/// some weeks.
fn request_tomorrow(parts: &Parts, body: &str) -> Response {
    if parts.uri.path() != "/availabilities.json" {
        return answer(parts, body);
    }
    let day = |days: i64| jiff::Timestamp::now() + jiff::SignedDuration::from_hours(24 * days);
    let days = json!([{ "slots": [], "appointment_request_slots": [day(1).to_string()] }]);
    Json(json!({ "next_slot": day(40).to_string(), "availabilities": days })).into_response()
}

#[tokio::test]
async fn shows_a_request_if_the_bookable_time_is_too_late() {
    let server = Server::start(request_tomorrow).await;
    let wanted = Wanted {
        reasons: vec!["Kontrolle".to_owned()],
        ..Wanted::default()
    };
    for (within, request) in [(Some(7), true), (None, false)] {
        let query = SearchQuery {
            within,
            ..dentists()
        };
        let found = server.client().earliest(&query, 1, None, &wanted).await;
        assert_eq!(found.unwrap().appointments[0].request, request);
    }
}

#[tokio::test]
async fn refuses_numbers_out_of_range() {
    let server = Server::start(answer).await;
    let client = server.client();
    for days in [0, 181] {
        let mut query = slots("/x/erika-muster", None);
        query.days = days;
        let error = client.slots(&query).await.unwrap_err();
        assert_eq!(error.status(), "invalid_input");
    }
    for check in [0, 51] {
        let error = client
            .earliest(&dentists(), check, None, &wanted(None, false))
            .await
            .unwrap_err();
        assert_eq!(error.status(), "invalid_input");
    }
    assert_eq!(server.count(), 0);
}
