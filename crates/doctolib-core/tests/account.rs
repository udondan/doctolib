//! The sign-in and the appointments of the account, with answers and cookies
//! written by hand.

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
use doctolib_core::{Account, Error, Keychain, Login};
use keyring_core::mock;
use secrecy::ExposeSecret as _;
use serde_json::json;

const REALM: &str = "/authn/patient/realms/doctolib-patient/protocol/openid-connect/auth";

/// A cookie that ends at the given second.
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

/// Doctolib and its identity service. A cookie named `good` or `newer` starts
/// a session.
fn doctolib(parts: &Parts, _: &str) -> Response {
    let sent = cookies(parts);
    match parts.uri.path() {
        "/auth/patient_de" => redirect(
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

/// Three pages of the past. The first names the next one, the second does not.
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
    // The replaced cookie is stored.
    let stored = keychain.get().unwrap().unwrap();
    assert!(stored.expose_secret().contains(".newer"));
    assert_eq!(server.count(), 3);

    let account = account(&server, Login::Keychain(keychain));
    assert_eq!(format!("{account:?}"), "Account { .. }");
    let found = account.appointments(false).await.unwrap();
    assert!(found.more);
    assert_eq!((found.pending.len(), found.past.len()), (0, 0));
    let [first, second] = &found.confirmed[..] else {
        panic!("two appointments")
    };
    assert_eq!(first.practitioner, "Dr. Erika Muster");
    assert_eq!(first.patient.as_deref(), Some("Mia Muster"));
    assert_eq!(first.visit_reason, None);
    let url = first.url.as_ref().unwrap();
    assert!(url.ends_with("/zahnmedizin/musterstadt/erika-muster"));
    assert_eq!((&*second.practitioner, &second.patient), ("", &None));
    for (name, count) in [("mia", 1), ("Muster  Mia", 1), ("Mi", 0), ("Max Muster", 0)] {
        let found = found.clone().only_for(name).unwrap();
        assert_eq!(found.confirmed.len(), count, "{name}");
    }
    assert!(found.clone().only_for(" ").is_err());

    // The session is used again.
    let found = account.appointments(true).await.unwrap();
    let days: Vec<_> = found.past.iter().map(|own| &own.start[..10]).collect();
    assert_eq!(
        days,
        ["2020-01-04", "2020-01-03", "2020-01-02", "2020-01-01"]
    );
    assert_eq!((found.confirmed.len(), found.more), (0, false));
    assert_eq!(server.count(), 11);
}

#[tokio::test]
async fn sends_the_cookie_only_to_the_identity_service() {
    let server = Server::start(doctolib).await;
    let client = server.client();
    let login = Login::Given(token("good", LATER).into());
    let account = Account::new(&client, &server.config, login).unwrap();
    account.appointments(false).await.unwrap();
    // Searches stay without cookies.
    client.keywords("x").await.unwrap_err();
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
async fn sends_no_cookies_without_encryption() {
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
        // The second time, the session has ended.
        if parts.uri.path() == "/account/appointments.json"
            && count.fetch_add(1, Ordering::Relaxed) == 1
        {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        // A cookie that was replaced does not work again.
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
async fn lists_the_people_also_after_the_session_has_ended() {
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
async fn reports_what_stops_a_sign_in() {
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
async fn keeps_a_replaced_cookie_when_a_later_step_fails() {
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
async fn stores_only_what_doctolib_accepts() {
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
