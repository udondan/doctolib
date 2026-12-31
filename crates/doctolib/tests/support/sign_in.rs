//! A local server that stands in for Doctolib's sign-in pages.

use std::sync::{Arc, Mutex};

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{AppendHeaders, Html, IntoResponse, Redirect, Response};
use serde_json::json;

const REALM: &str = "/authn/patient/realms/doctolib-patient/";

/// What the server knows.
#[derive(Default)]
pub struct State {
    /// Every request.
    pub requests: Vec<String>,
    /// Number of the only valid sign-in. Every renewal replaces it.
    pub valid: u32,
    /// Whether to refuse the email, like a bot protection.
    pub refuses: bool,
    /// Whether to ask for something that only the user can do.
    pub puzzles: bool,
}

pub type Shared = Arc<Mutex<State>>;

/// Doctolib's sign-in cookies with this number.
fn cookies(number: u32) -> AppendHeaders<[(&'static str, String); 2]> {
    let identity = format!("KEYCLOAK_IDENTITY=eyJhbGci.x.{number}; Path={REALM}");
    let token = format!("_doctolib_idp_access_token={number}; Path=/");
    AppendHeaders([("set-cookie", identity), ("set-cookie", token)])
}

fn form(next: &str, field: &str) -> Response {
    Html(format!(
        "<form method=post action='{next}'><input name=v autocomplete='{field}'>\
         <button type=submit>Weiter</button></form>"
    ))
    .into_response()
}

async fn respond(state: Shared, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 1000).await.unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    let sent = parts
        .headers
        .get("cookie")
        .map(|value| value.to_str().unwrap().to_owned());
    let sent = sent.unwrap_or_default();
    let state = &mut *state.lock().unwrap();
    let path = parts.uri.path();
    state.requests.push(path.to_owned());
    let known = sent.contains(&format!("_doctolib_idp_access_token={}", state.valid));
    let identity = format!("KEYCLOAK_IDENTITY=eyJhbGci.x.{}", state.valid);
    let mut signed_in = |to: &str| {
        state.valid += 1;
        (cookies(state.valid), Redirect::to(to)).into_response()
    };
    match path {
        "/account/appointments" if known => Html("ok").into_response(),
        "/account/appointments" => Redirect::to("/authn/start").into_response(),
        "/account/appointments.json" if known => {
            axum::Json(json!({ "data": { "confirmed": [] } })).into_response()
        }
        "/account/master_patients.json" if known => axum::Json(json!([])).into_response(),
        "/account/documents.json" if known => {
            axum::Json(json!({ "last_page": true, "documents": [] })).into_response()
        }
        "/account/master_patients.json"
        | "/account/documents.json"
        | "/account/appointments.json" => StatusCode::UNAUTHORIZED.into_response(),
        "/auth/patient_de" | "/auth/patient_it" => {
            Redirect::to(&format!("{REALM}renew")).into_response()
        }
        "/authn/start" if state.puzzles => {
            Html("<input value='made up'><button>Are you sure?</button>").into_response()
        }
        "/authn/start" => Html(
            "<button>Registrieren</button>\
             <button onclick=\"location='/authn/user'\">Einloggen</button>",
        )
        .into_response(),
        "/authn/user" => form("/authn/password", "username"),
        "/authn/password" if state.refuses => StatusCode::FORBIDDEN.into_response(),
        "/authn/password" if body == "v=a%40example.org" => form("/authn/code", "current-password"),
        "/authn/code" if body != "v=made+up" => {
            Html("<form><input autocomplete=current-password aria-invalid=true></form>")
                .into_response()
        }
        "/authn/code" if sent.contains("device=known") => signed_in("/account/appointments"),
        "/authn/end" if body == "v=123456" => {
            let device = AppendHeaders([("set-cookie", "device=known; Path=/; Max-Age=9999")]);
            (device, signed_in("/account/appointments")).into_response()
        }
        "/authn/code" | "/authn/end" => form("/authn/end", "one-time-code"),
        path if path == format!("{REALM}renew") => {
            if sent.contains(&identity) {
                signed_in("/")
            } else {
                Html("sign in").into_response()
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Starts a server that runs until the test ends. Returns its URL.
pub fn serve() -> (String, Shared) {
    let state = Shared::default();
    let shared = Arc::clone(&state);
    let (send, address) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        runtime.unwrap().block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            send.send(listener.local_addr().unwrap()).unwrap();
            let app =
                axum::Router::new().fallback(move |request| respond(Arc::clone(&shared), request));
            axum::serve(listener, app).await
        })
    });
    (format!("http://{}", address.recv().unwrap()), state)
}
