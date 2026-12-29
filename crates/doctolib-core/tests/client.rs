//! The client against a server on loopback, with answers written by hand.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use doctolib_core::{Client, Config, Country, Error};
use serde_json::json;

/// A server that gives every request the same answer, and what it received.
struct Server {
    config: Config,
    requests: Received,
}

type Received = Arc<Mutex<Vec<(axum::http::request::Parts, String)>>>;

impl Server {
    async fn start<R>(answer: impl Fn() -> R + Clone + Send + Sync + 'static) -> Self
    where
        R: IntoResponse + 'static,
    {
        let requests = Received::default();
        let handler = move |State(requests): State<Received>, request: Request| async move {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let body = String::from_utf8(body.to_vec()).unwrap();
            requests.lock().unwrap().push((parts, body));
            answer().into_response() as Response
        };
        let app = Router::new()
            .fallback(handler)
            .with_state(Arc::clone(&requests));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = Config::new(Country::Germany, &|_| None);
        config.base_url = format!("http://{}", listener.local_addr().unwrap());
        config.state_dir = None;
        config.limits.interval = Duration::ZERO;
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { config, requests }
    }

    fn client(&self) -> Client {
        Client::new(&self.config).unwrap()
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

/// The status of the error that an answer leads to, and how many requests
/// two calls send.
async fn failure<R>(answer: impl Fn() -> R + Clone + Send + Sync + 'static) -> (&'static str, usize)
where
    R: IntoResponse + 'static,
{
    let server = Server::start(answer).await;
    let client = server.client();
    let first = client.keywords("Zahnarzt").await.unwrap_err();
    let second = client.keywords("Zahnarzt").await.unwrap_err();
    assert_eq!(first.status(), second.status());
    (first.status(), server.count())
}

#[tokio::test]
async fn finds_keywords_like_a_browser_without_cookies() {
    let server = Server::start(|| {
        let body = json!({
            "searchEntries": [{ "slug": "zahnmedizin", "name": "Zahnarzt", "id": "1", "kind": "SPECIALITY" }],
            "profiles": [
                {
                    "title": "Dr.", "firstName": "Erika", "name": "Muster ",
                    "speciality": "Zahnärztin", "organizationStatus": null,
                    "city": "Musterstadt", "link": "/zahnmedizin/musterstadt/erika-muster",
                },
                {
                    "title": null, "firstName": null, "name": "Praxis Beispiel",
                    "speciality": null, "organizationStatus": "Zahnarztpraxis",
                    "city": null, "link": "https://example.org/praxis",
                },
            ],
        });
        ([("set-cookie", "tracking=1")], axum::Json(body))
    })
    .await;
    let client = server.client();
    let found = client.keywords(" Zahnarzt ").await.unwrap();
    assert_eq!(found.keywords[0].slug, "zahnmedizin");
    assert_eq!(found.keywords[0].name, "Zahnarzt");
    let [erika, praxis] = &found.profiles[..] else {
        panic!("{found:?}")
    };
    assert_eq!(erika.name, "Dr. Erika Muster");
    assert_eq!(erika.kind.as_deref(), Some("Zahnärztin"));
    let page = format!(
        "{}/zahnmedizin/musterstadt/erika-muster",
        server.config.base_url
    );
    assert_eq!(erika.url.as_ref(), Some(&page));
    assert_eq!(praxis.kind.as_deref(), Some("Zahnarztpraxis"));
    assert_eq!(praxis.url, None, "links to other sites are dropped");

    client.keywords("Zahnarzt").await.unwrap();
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for (parts, body) in requests.iter() {
        assert_eq!(parts.method, "POST");
        assert_eq!(parts.uri, "/patient-health-search/api/v1/autocomplete");
        assert_eq!(body, r#"{"query":"Zahnarzt"}"#);
        assert_eq!(
            parts.headers["user-agent"],
            doctolib_core::client::USER_AGENT
        );
        assert!(!parts.headers.contains_key("cookie"));
    }
}

#[tokio::test]
async fn sends_nothing_after_a_refusal() {
    assert_eq!(failure(|| StatusCode::FORBIDDEN).await, ("blocked", 1));
    assert_eq!(
        failure(|| StatusCode::TOO_MANY_REQUESTS).await,
        ("blocked", 1)
    );
    assert_eq!(
        failure(|| axum::response::Html("Just a moment")).await,
        ("blocked", 1)
    );
    let challenge = || {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            [("cf-mitigated", "challenge")],
        )
    };
    assert_eq!(failure(challenge).await, ("blocked", 1));
}

#[tokio::test]
async fn waits_as_long_as_doctolib_says() {
    let server = Server::start(|| (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "7200")])).await;
    let error = server.client().keywords("x").await.unwrap_err();
    let Error::Blocked { until } = error else {
        panic!("{error}")
    };
    let left = until.duration_since(jiff::Timestamp::now()).as_secs();
    assert!((7100..=7200).contains(&left), "{left}");
}

#[tokio::test]
async fn reports_other_errors() {
    assert_eq!(failure(|| StatusCode::NOT_FOUND).await, ("not_found", 2));
    assert_eq!(
        failure(|| StatusCode::INTERNAL_SERVER_ERROR).await,
        ("unavailable", 2)
    );
    let elsewhere = || (StatusCode::FOUND, [("location", "http://127.0.0.1:1/")]);
    assert_eq!(failure(elsewhere).await, ("unavailable", 2));
    assert_eq!(
        failure(|| axum::Json(json!({}))).await,
        ("unexpected_answer", 2)
    );
}

#[tokio::test]
async fn reports_what_never_gets_an_answer() {
    let mut server = Server::start(|| StatusCode::OK).await;
    let error = server.client().keywords("  ").await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
    assert_eq!(server.count(), 0);

    // Nothing accepts the connection, so there is never an answer.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.config.base_url = format!("http://{}", silent.local_addr().unwrap());
    server.config.timeout = Duration::from_millis(100);
    let error = server.client().keywords("x").await.unwrap_err();
    assert_eq!(error.status(), "timeout");

    server.config.timeout = Duration::from_secs(5);
    server.config.base_url = "http://127.0.0.1:1".to_owned();
    let error = server.client().keywords("x").await.unwrap_err();
    assert_eq!(error.status(), "unavailable");

    server.config.base_url = "nonsense".to_owned();
    let error = Client::new(&server.config).unwrap_err();
    assert_eq!(error.status(), "invalid_input");
}
