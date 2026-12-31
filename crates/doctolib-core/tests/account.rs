//! Sign-in and account tests, using handwritten responses and cookies.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Json;
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use base64::Engine as _;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use common::Server;
use doctolib_core::{Account, Client, Country, Error, Keychain, Login, Reader};
use keyring_core::mock;
use secrecy::ExposeSecret as _;
use serde_json::json;

const REALM: &str = "/authn/patient/realms/doctolib-patient/protocol/openid-connect/auth";

/// Creates a token that expires at the given Unix time.
fn token(name: &str, end: i64) -> String {
    let claims = BASE64_URL_SAFE_NO_PAD.encode(json!({ "exp": end }).to_string());
    format!("eyJhbGci.{claims}.{name}")
}

const LATER: i64 = 4_000_000_000;

fn cookies(parts: &Parts) -> &str {
    let cookies = parts.headers.get("cookie");
    cookies.map_or("", |cookies| cookies.to_str().unwrap())
}

fn redirect(to: &str, cookies: &[&str]) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert("location", to.parse().unwrap());
    for cookie in cookies {
        headers.append("set-cookie", cookie.parse().unwrap());
    }
    (StatusCode::FOUND, headers).into_response()
}

/// Fake Doctolib with its identity service. Tokens named `good` or `newer`
/// start a session.
fn doctolib(parts: &Parts, _: &str) -> Response {
    let sent = cookies(parts);
    match parts.uri.path() {
        "/auth/patient_de" | "/auth/patient_it" => redirect(
            &format!("{REALM}?state=1"),
            &["_doctolib_session=a; Path=/"],
        ),
        REALM if sent.contains(".good") || sent.contains(".newer") => {
            let path = "/authn/patient/realms/doctolib-patient/";
            let newer = format!("KEYCLOAK_IDENTITY={}; Path={path}", token("newer", LATER));
            redirect("/auth/patient_de/callback?code=1", &[&newer])
        }
        REALM if sent.contains(".away") => redirect("https://example.org/", &[]),
        REALM if sent.contains(".loop") => redirect("/auth/patient_de", &[]),
        REALM if sent.contains(".down") => StatusCode::BAD_GATEWAY.into_response(),
        REALM if sent.contains(".blocked") => StatusCode::FORBIDDEN.into_response(),
        REALM => axum::response::Html("the page to sign in").into_response(),
        "/auth/patient_de/callback" => {
            redirect("/", &["_doctolib_idp_access_token=t; Path=/; HttpOnly"])
        }
        _ if sent.contains("_doctolib_idp_access_token=t") => match parts.uri.query() {
            None => Json(appointments()).into_response(),
            Some(query) => Json(past(query)).into_response(),
        },
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

/// Three pages of past appointments. The first uses a cursor, the second
/// doesn't.
fn past(query: &str) -> serde_json::Value {
    let page = |day: u32, next: serde_json::Value| {
        let done = json!([{ "start_date": format!("2020-01-{day:02}T08:00:00.000+01:00") }]);
        json!({ "data": { "done": done, "has_next_page": day > 1, "next_cursor": next } })
    };
    match query {
        "past=true&page=1" => page(4, json!("c-3")),
        "past=true&page=1&cursor=c-3" => page(3, json!(7)),
        "past=true&page=1&cursor=7" => page(2, json!(null)),
        "past=true&page=2" => page(1, json!(null)),
        _ => panic!("{query}"),
    }
}

fn appointments() -> serde_json::Value {
    json!({ "data": {
        "confirmed": [
            {
                "start_date": "2027-01-21T13:30:00.000+01:00",
                "end_date": "2027-01-21T13:45:00.000+01:00",
                "canceled": false, "substitute_name": null,
                "profile": {
                    "name_with_title": "Dr. Erika Muster", "speciality": "Zahnärztin",
                    "link": "/zahnmedizin/musterstadt/erika-muster",
                },
                "visit_motive": { "id": 1, "name": null },
                "patient": { "first_name": "Mia", "last_name": "Muster" },
            },
            { "start_date": "2027-02-01T08:00:00.000+01:00", "patient": {} },
        ],
        "done": [], "has_next_page": true,
    } })
}

fn account(server: &Server, login: Login) -> Account {
    Account::new(&server.client(), &server.config, login).unwrap()
}

fn paths(server: &Server) -> Vec<String> {
    let requests = server.requests.lock().unwrap();
    requests
        .iter()
        .map(|(parts, _)| parts.uri.path().to_owned())
        .collect()
}

fn mock_keychain() -> Keychain {
    Keychain::with_store(mock::Store::new().unwrap())
}

#[tokio::test]
async fn signs_in_and_lists_the_appointments() {
    let server = Server::start(doctolib).await;
    let keychain = mock_keychain();
    let text = format!("a=1; KEYCLOAK_IDENTITY={}; b=2", token("good", LATER));
    let found = Account::login(&server.client(), &server.config, &keychain, &text).await;
    assert!(found.unwrap().signed_in);
    // The rotated cookie is saved.
    let stored = keychain.get().unwrap().unwrap();
    assert!(stored.expose_secret().contains(".newer"));
    assert_eq!(server.count(), 3);

    let account = account(&server, Login::Keychain(keychain));
    assert_eq!(format!("{account:?}"), "Account { .. }");
    let found = account.appointments(false).await.unwrap();
    assert!(found.has_more);
    assert_eq!((found.pending.len(), found.past.len()), (0, 0));
    let [first, second] = &found.confirmed[..] else {
        panic!("two appointments")
    };
    assert_eq!(first.practitioner, "Dr. Erika Muster");
    assert_eq!(first.patient.as_deref(), Some("Mia Muster"));
    assert_eq!(first.appointment_type, None);
    let url = first.url.as_ref().unwrap();
    assert!(url.ends_with("/zahnmedizin/musterstadt/erika-muster"));
    assert_eq!((&*second.practitioner, &second.patient), ("", &None));
    for (name, count) in [("mia", 1), ("Muster  Mia", 1), ("Mi", 0), ("Max Muster", 0)] {
        let found = found.clone().only_for(name).unwrap();
        assert_eq!(found.confirmed.len(), count, "{name}");
    }
    assert!(found.clone().only_for(" ").is_err());

    // The session is reused.
    let found = account.appointments(true).await.unwrap();
    let days: Vec<_> = found.past.iter().map(|own| &own.start[..10]).collect();
    assert_eq!(
        days,
        ["2020-01-04", "2020-01-03", "2020-01-02", "2020-01-01"]
    );
    assert_eq!((found.confirmed.len(), found.has_more), (0, false));
    assert_eq!(server.count(), 11);
}

#[tokio::test]
async fn sends_the_cookie_only_to_the_identity_service() {
    let server = Server::start(doctolib).await;
    let client = server.client();
    let login = Login::Given(token("good", LATER).into());
    let account = Account::new(&client, &server.config, login).unwrap();
    account.appointments(false).await.unwrap();
    // Searches still don't use cookies.
    client.lookup("x").await.unwrap_err();
    let requests = server.requests.lock().unwrap();
    for (parts, _) in requests.iter() {
        let path = parts.uri.path();
        let sent = cookies(parts);
        assert_eq!(sent.contains("KEYCLOAK_IDENTITY"), path == REALM, "{path}");
        if path.contains("autocomplete") {
            assert_eq!(sent, "");
        }
    }
    assert_eq!(requests.len(), 5);
}

#[tokio::test]
async fn never_sends_cookies_without_https() {
    let mut server = Server::start(doctolib).await;
    server.config.base_url = "http://www.example.org".to_owned();
    let login = Login::Given(token("good", LATER).into());
    let error = Account::new(&server.client(), &server.config, login).unwrap_err();
    assert_eq!(error.status(), "invalid_input");
}

#[tokio::test]
async fn starts_a_new_session_when_doctolib_ends_it() {
    let refused = Arc::new(AtomicUsize::new(0));
    let used = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&refused);
    let server = Server::start(move |parts, body| {
        // The session has expired by the second request.
        if parts.uri.path() == "/account/appointments.json"
            && count.fetch_add(1, Ordering::Relaxed) == 1
        {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        // A rotated cookie can't be used again.
        let replaced = parts.uri.path() == REALM && cookies(parts).contains(".good");
        if replaced && used.fetch_add(1, Ordering::Relaxed) > 0 {
            return axum::response::Html("the page to sign in").into_response();
        }
        doctolib(parts, body)
    })
    .await;
    let account = account(&server, Login::Given(token("good", LATER).into()));
    account.appointments(false).await.unwrap();
    account.appointments(true).await.unwrap();
    assert_eq!(refused.load(Ordering::Relaxed), 6);
    let starts = paths(&server);
    let starts = starts.iter().filter(|path| *path == "/auth/patient_de");
    assert_eq!(starts.count(), 2);
}

#[tokio::test]
async fn signs_in_on_another_countrys_site() {
    let mut server = Server::start(doctolib).await;
    server.config.country = Country::Italy;
    let account = account(&server, Login::Given(token("good", LATER).into()));
    let found = account.appointments(false).await.unwrap();
    assert_ne!(found.confirmed.len(), 0);
    assert!(paths(&server).contains(&"/auth/patient_it".to_owned()));
    let reader = account.reader(&server.client()).await.unwrap().client();
    assert!(reader.is_signed_in());
    let german = reader.for_country(Country::Germany).unwrap();
    assert!(!german.is_signed_in());

    // It never gets a cookie from another site.
    let before = server.count();
    let claims = r#"{"iss":"https://www.doctolib.de/authn/x"}"#;
    let foreign = format!("eyJ.{}.good", BASE64_URL_SAFE_NO_PAD.encode(claims));
    let given = self::account(&server, Login::Given(foreign.clone().into()));
    let error = given.appointments(false).await.unwrap_err();
    assert_eq!(error.status(), "login_required");
    let (client, keychain) = (server.client(), mock_keychain());
    let login = Account::login(&client, &server.config, &keychain, &foreign);
    let error = login.await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    assert_eq!(server.count(), before);

    // Changes are only supported in Germany.
    let before = server.count();
    let error = account.cancel("a-1", "cannot_attend", "").await;
    assert_eq!(error.unwrap_err().status(), "invalid_input");
    assert_eq!(server.count(), before);
}

#[tokio::test]
async fn lists_people_after_the_session_expired() {
    let refused = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&refused);
    let server = Server::start(move |parts, body| {
        if parts.uri.path() != "/account/master_patients.json" {
            return doctolib(parts, body);
        }
        if count.fetch_add(1, Ordering::Relaxed) == 0 {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Json(json!([{ "uuid": "u-1", "kind": "main", "first_name": "Erika" }])).into_response()
    })
    .await;
    let account = account(&server, Login::Given(token("good", LATER).into()));
    account.appointments(false).await.unwrap();
    let found = account.people().await.unwrap();
    assert_eq!(found.people[0].name, "Erika");
    assert_eq!(refused.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn reports_why_a_sign_in_failed() {
    let server = Server::start(doctolib).await;
    for (login, status, requests) in [
        (Login::None, "login_required", 0),
        (Login::Keychain(mock_keychain()), "login_required", 0),
        (Login::Given(token("good", 1).into()), "login_required", 0),
        (
            Login::Given(token("other", LATER).into()),
            "login_required",
            2,
        ),
        (
            Login::Given(token("loop", LATER).into()),
            "login_required",
            6,
        ),
        (
            Login::Given(token("away", LATER).into()),
            "unexpected_answer",
            2,
        ),
        (Login::Given(token("blocked", LATER).into()), "blocked", 2),
        (Login::Given(token("down", LATER).into()), "unavailable", 2),
    ] {
        let before = server.count();
        let shown = format!("{login:?}");
        let error = account(&server, login)
            .appointments(false)
            .await
            .unwrap_err();
        assert_eq!(error.status(), status, "{shown}");
        assert_eq!(server.count() - before, requests, "{status}");
    }
}

#[tokio::test]
async fn saves_a_rotated_cookie_even_if_a_later_step_fails() {
    let server = Server::start(|parts, body| {
        if parts.uri.path() == "/auth/patient_de/callback" {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        doctolib(parts, body)
    })
    .await;
    let keychain = mock_keychain();
    keychain.set(&token("good", LATER).into()).unwrap();
    let account = account(&server, Login::Keychain(keychain.clone()));
    let error = account.appointments(false).await.unwrap_err();
    assert_eq!(error.status(), "unavailable");
    let stored = keychain.get().unwrap().unwrap();
    assert!(stored.expose_secret().contains(".newer"));
}

#[tokio::test]
async fn stores_only_accepted_cookies() {
    let server = Server::start(doctolib).await;
    let keychain = mock_keychain();
    let login = async |text: String| {
        let found = Account::login(&server.client(), &server.config, &keychain, &text).await;
        found.unwrap_err()
    };
    let error = login("nothing".to_owned()).await;
    assert!(matches!(error, Error::InvalidInput(_)), "{error}");
    let error = login(token("other", LATER)).await;
    assert!(matches!(error, Error::LoginRequired), "{error}");
    assert!(keychain.get().unwrap().is_none());
}

/// A practice that only shows its full name to patients who are signed in.
fn practice(parts: &Parts, body: &str) -> Response {
    if !parts.uri.path().ends_with("/info.json") {
        return doctolib(parts, body);
    }
    let known = cookies(parts).contains("_doctolib_idp_access_token=t");
    let name = if known { "Praxis Muster" } else { "Praxis" };
    Json(json!({ "data": {
        "profile": { "name_with_title": name }, "places": [], "visit_motives": [], "agendas": [],
    } }))
    .into_response()
}

async fn practice_name(client: &Client) -> String {
    client.profile("/x/praxis-muster").await.unwrap().name
}

#[tokio::test]
async fn searches_with_the_session_if_signed_in() {
    let mut server = Server::start(practice).await;
    let state = tempfile::tempdir().unwrap();
    server.config.state_dir = Some(state.path().to_owned());
    let keychain = mock_keychain();
    keychain.set(&token("good", LATER).into()).unwrap();
    let kept = account(&server, Login::Keychain(keychain));
    let anonymous = server.client();
    // The second time, the session is reused.
    for sessions in [1, 1] {
        let reader = kept.reader(&anonymous).await.unwrap();
        assert!(matches!(reader, Reader::SignedIn(_)));
        let client = reader.client();
        assert_eq!(practice_name(&client).await, "Praxis Muster");
        let started = paths(&server);
        let started = started.iter().filter(|path| *path == "/auth/patient_de");
        assert_eq!(started.count(), sessions);

        // Other countries never see the cookies, not even on the same server.
        let french = client.for_country(Country::France).unwrap();
        assert!(!french.is_signed_in());
        assert_eq!(practice_name(&french).await, "Praxis");
        let german = french.for_country(Country::Germany).unwrap();
        assert_eq!(practice_name(&german).await, "Praxis Muster");
    }

    // Both versions are cached separately. Signing out deletes only one.
    assert_eq!(practice_name(&anonymous).await, "Praxis");
    let files = || {
        std::fs::read_dir(state.path().join("profiles"))
            .unwrap()
            .count()
    };
    assert_eq!(files(), 3);
    anonymous.forget_account().unwrap();
    assert_eq!(files(), 2);

    // A fixed cookie may belong to a different account each time.
    let given = account(&server, Login::Given(token("good", LATER).into()));
    let client = given.reader(&anonymous).await.unwrap().client();
    assert_eq!(practice_name(&client).await, "Praxis Muster");
    assert_eq!(files(), 2);

    // Without a sign-in, a client from another account becomes anonymous.
    let nobody = account(&server, Login::None);
    let client = nobody.reader(&client).await.unwrap().client();
    assert!(!client.is_signed_in());
    assert_eq!(practice_name(&client).await, "Praxis");
}

#[tokio::test]
async fn searches_anonymously_without_a_session() {
    let server = Server::start(practice).await;
    let anonymous = server.client();
    let reader = account(&server, Login::None).reader(&anonymous).await;
    assert!(matches!(reader, Ok(Reader::Anonymous(_))));
    assert_eq!(server.count(), 0);

    // An expired cookie is only tried once.
    let expired = account(&server, Login::Given(token("other", LATER).into()));
    for _ in 0..2 {
        let reader = expired.reader(&anonymous).await.unwrap();
        assert!(matches!(reader, Reader::Expired(_)));
        assert_eq!(practice_name(&reader.client()).await, "Praxis");
    }
    let started = paths(&server);
    let started = started.iter().filter(|path| *path == "/auth/patient_de");
    assert_eq!(started.count(), 1);

    // If the identity service is down, searches still work.
    let down = account(&server, Login::Given(token("down", LATER).into()));
    let reader = down.reader(&anonymous).await.unwrap();
    assert!(matches!(reader, Reader::Expired(_)));
    // If it refuses the request, nothing else is sent either.
    let blocked = account(&server, Login::Given(token("blocked", LATER).into()));
    let error = blocked.reader(&anonymous).await.unwrap_err();
    assert_eq!(error.status(), "blocked");
}
