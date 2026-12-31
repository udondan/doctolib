//! What several end-to-end tests need.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use serde_json::json;

/// A server with one free appointment, which can be booked and canceled. It
/// counts the confirmations and whether a reservation is left.
pub async fn practice(
    stuck: bool,
    wants_address: bool,
) -> (String, Arc<Mutex<(usize, bool, bool)>>) {
    practice_that_ends(stuck, wants_address, Arc::default()).await
}

/// Like [`practice`]. While `ends` is set, the session has ended, until the
/// client starts a new one after it was refused.
pub async fn practice_that_ends(
    stuck: bool,
    wants_address: bool,
    ends: Arc<AtomicBool>,
) -> (String, Arc<Mutex<(usize, bool, bool)>>) {
    let state = Arc::new(Mutex::new((0, false, false)));
    let shared = Arc::clone(&state);
    let refused = AtomicBool::new(false);
    let ended = Arc::new((ends, refused));
    let app = axum::Router::new().fallback(move |request: axum::extract::Request| async move {
        let (ends, refused) = &*ended;
        let (confirmed, held, booked) = &mut *shared.lock().unwrap();
        let path = request.uri().path().to_owned();
        let discard = request.method() == axum::http::Method::DELETE;
        let own = json!({ "id": 7, "start_date": "2099-01-20T09:00:00.000+01:00" });
        let body = match &*path {
            "/account/appointments" => return axum::response::Html("").into_response(),
            "/auth/patient_de" if refused.swap(false, Ordering::Relaxed) => {
                ends.store(false, Ordering::Relaxed);
                json!({})
            }
            "/account/appointments.json" if ends.load(Ordering::Relaxed) => {
                refused.store(true, Ordering::Relaxed);
                return StatusCode::UNAUTHORIZED.into_response();
            }
            "/account/appointments.json" => {
                let list = if *booked { vec![own] } else { vec![] };
                json!({ "data": { "confirmed": list } })
            }
            "/account/appointments/7" => {
                *booked = false;
                json!({})
            }
            "/account/documents.json" => json!({ "last_page": true, "documents": [{
                "id": "1a2b3c4d-1", "created_at": "2027-01-31T10:00:00.000Z",
                "kind": "prescription", "creator_label": "Dr. Erika Muster",
                "content_type": "application/pdf", "download_path": "/file",
                "master_patient": { "first_name": "Mia" },
            }, {
                "id": "5e6f7a8b-2", "created_at": "soon", "is_created_by_self": true,
            }] }),
            "/file" => return "%PDF-1.7".into_response(),
            "/account/master_patients.json" => {
                json!([{ "uuid": "u", "kind": "main", "first_name": "Erika" }])
            }
            "/online_booking/draft.json" if discard && stuck => {
                return StatusCode::BAD_REQUEST.into_response();
            }
            "/online_booking/draft.json" => {
                *held &= !discard;
                json!({ "draft": held.then_some(1) })
            }
            "/availabilities.json" => {
                json!({ "availabilities": [{ "slots": ["2099-01-20T09:00:00.000+01:00"] }] })
            }
            path if path.ends_with("select_slot") => {
                *held = true;
                json!({ "draft_rules": [] })
            }
            path if path.ends_with("patient_form") => json!({
                "draft": { "booking_requirements": {
                    "fields": { "requires_postal_address_fields": wants_address },
                } },
                "patient": {
                    "uuid": "u", "first_name": "x", "last_name": "x", "birthdate": "1990-01-01",
                    "legal_gender": "female",
                },
                "profile": { "id": 9 },
            }),
            path if path.ends_with("patient_confirm") => {
                *confirmed += 1;
                (*held, *booked) = (false, true);
                json!({ "final_step": true })
            }
            _ => json!({ "data": {
                "profile": { "id": 9, "name_with_title": "Praxis Muster" }, "places": [],
                "visit_motives": [{ "id": 1, "name": "Kontrolle" }],
                "agendas": [{ "id": 2, "practice_id": 3, "visit_motive_ids": [1] }],
            } }),
        };
        let session = [("set-cookie", "_doctolib_idp_access_token=x; Path=/")];
        (session, axum::Json(body)).into_response()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, state)
}
