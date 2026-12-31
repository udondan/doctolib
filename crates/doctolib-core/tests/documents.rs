//! The documents of the account, with answers written by hand.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Json;
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse as _, Response};
use common::Server;
use doctolib_core::{Account, DocumentFilter, Login};
use jiff::civil::date;
use serde_json::{Value, json};

const PDF: &[u8] = b"%PDF-1.7 a prescription";

fn document(id: &str, more: &Value) -> Value {
    let mut document = json!({
        "id": id, "created_at": "2027-01-31T23:30:00.000Z", "kind": "prescription",
        "title": null, "creator_label": "Dr. Erika Muster", "content_type": "application/pdf",
        "is_created_by_self": false, "viewed_at": "2027-02-01T08:00:00.000Z",
        "master_patient": { "first_name": "Erika", "last_name": "Muster" },
        "download_path": format!("/files/{id}"),
    });
    let more = more.as_object().unwrap().clone();
    document.as_object_mut().unwrap().extend(more);
    document
}

/// Two pages of documents, and their files.
fn doctolib(parts: &Parts, _: &str) -> Response {
    let query = parts.uri.query().unwrap_or_default();
    let to = |url: &str| (StatusCode::FOUND, [("location", url.to_owned())]).into_response();
    match parts.uri.path() {
        "/account/documents.json" if query == "page=1" => {
            let mia = json!({ "first_name": "Mia", "last_name": "Muster" });
            let documents = [
                document("aa-1", &json!({ "viewed_at": null, "master_patient": mia })),
                document("aa-2", &json!({ "kind": "invoice", "title": "Rechnung" })),
            ];
            Json(json!({ "documents": documents, "last_page": false })).into_response()
        }
        "/account/documents.json" => {
            let own = json!({
                "is_created_by_self": true, "viewed_at": null, "title": " ", "creator_label": "-",
                "created_at": "2026-01-01T10:00:00.000Z", "master_patient": null,
                "content_type": "image/png",
            });
            let documents = [
                document("bb-3", &own),
                document(
                    "cc-4",
                    &json!({ "content_type": "image/jpeg", "created_at": "soon" }),
                ),
                document("dd-5", &json!({ "download_path": "https://example.org/x" })),
                document("ee-6", &json!({ "content_type": null })),
                document("ff-7", &json!({ "content_type": "text/plain" })),
            ];
            Json(json!({ "documents": documents, "last_page": true })).into_response()
        }
        "/files/aa-1" => to("/storage/1?signature=x"),
        "/files/aa-2" => to("http://example.org/file"),
        "/files/bb-3" => b"\x89PNG...".into_response(),
        "/files/cc-4" => "encrypted".into_response(),
        "/files/ff-7" => "a note".into_response(),
        "/files/ee-6" => StatusCode::NOT_FOUND.into_response(),
        "/storage/1" => PDF.into_response(),
        _ => {
            let session = [("set-cookie", "_doctolib_idp_access_token=t; Path=/")];
            session.into_response()
        }
    }
}

fn account(server: &Server) -> Account {
    let login = Login::Given("eyJhbGci.x.sig".into());
    Account::new(&server.client(), &server.config, login).unwrap()
}

#[tokio::test]
async fn lists_the_documents_that_fit() {
    let server = Server::start(doctolib).await;
    let account = account(&server);
    let list = async |filter| {
        let found = account.documents(&filter).await.unwrap().documents;
        found.into_iter().map(|one| one.id).collect::<Vec<_>>()
    };
    let every = DocumentFilter::default();
    assert!(every.is_empty());
    let all = account.documents(&every).await.unwrap().documents;
    assert_eq!(all.len(), 7);
    let (mia, own) = (&all[0], &all[2]);
    assert_eq!(mia.day(), Some(date(2027, 2, 1)));
    assert_eq!(mia.patient.as_deref(), Some("Mia Muster"));
    assert!(mia.unread && !mia.uploaded);
    // Whoever uploads something knows it.
    assert!(!own.unread && own.uploaded && own.title.is_none() && own.patient.is_none());
    assert_eq!(own.from, None);

    let filter = DocumentFilter {
        person: Some("mia".to_owned()),
        ..every.clone()
    };
    assert_eq!(list(filter).await, ["aa-1"]);
    let filter = DocumentFilter {
        kind: Some("Invoice".to_owned()),
        ..every.clone()
    };
    assert_eq!(list(filter).await, ["aa-2"]);
    let filter = DocumentFilter {
        since: Some(date(2027, 2, 1)),
        ..every.clone()
    };
    assert_eq!(list(filter).await, ["aa-1", "aa-2", "dd-5", "ee-6", "ff-7"]);
    let filter = DocumentFilter {
        unread: true,
        ..every.clone()
    };
    assert_eq!(list(filter).await, ["aa-1"]);
    let filter = DocumentFilter {
        person: Some(" ".to_owned()),
        ..every
    };
    let error = account.documents(&filter).await.unwrap_err();
    assert_eq!(error.status(), "invalid_input");
}

#[tokio::test]
async fn reads_the_files() {
    let server = Server::start(doctolib).await;
    let account = account(&server);
    let all = account.documents(&DocumentFilter::default()).await.unwrap();
    let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
    let chosen = all.clone().chosen(&ids(&["bb", "aa-1", "bb-3"])).unwrap();
    let names: Vec<_> = chosen.documents.iter().map(|one| &*one.id).collect();
    assert_eq!(names, ["bb-3", "aa-1"]);
    for (id, status) in [
        ("aa", "invalid_input"),
        ("x", "not_found"),
        (" ", "not_found"),
    ] {
        let error = all.clone().chosen(&ids(&[id])).unwrap_err();
        assert_eq!(error.status(), status);
    }

    let content = account.content(&all.documents[0]).await.unwrap();
    assert_eq!(content, PDF);
    let last = server.requests.lock().unwrap().pop().unwrap();
    assert_eq!(last.0.uri, "/storage/1?signature=x");
    for other in [2, 6] {
        assert!(account.content(&all.documents[other]).await.is_ok());
    }
    for (i, status) in [
        // Without encryption, on another server.
        (1, "unexpected_answer"),
        // Not the picture that it should be.
        (3, "unexpected_answer"),
        (4, "not_found"),
        (5, "unavailable"),
    ] {
        let error = account.content(&all.documents[i]).await.unwrap_err();
        assert_eq!(error.status(), status, "{i}");
    }
}

#[tokio::test]
async fn starts_a_new_session_for_the_documents() {
    let refused = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&refused);
    let server = Server::start(move |parts, body| {
        let list = parts.uri.path() == "/account/documents.json";
        let file = parts.uri.path() == "/files/aa-1";
        if file || (list && count.fetch_add(1, Ordering::Relaxed) == 2) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        doctolib(parts, body)
    })
    .await;
    let account = account(&server);
    let every = DocumentFilter::default();
    account.documents(&every).await.unwrap();
    let found = account.documents(&every).await.unwrap();
    assert_eq!(refused.load(Ordering::Relaxed), 5);
    let error = account.content(&found.documents[0]).await.unwrap_err();
    assert_eq!(error.status(), "login_required");
}

#[tokio::test]
async fn stops_when_a_file_leads_in_circles() {
    let server = Server::start(|parts, body| {
        if parts.uri.path().starts_with("/files/") {
            return (StatusCode::FOUND, [("location", "/files/again")]).into_response();
        }
        doctolib(parts, body)
    })
    .await;
    let account = account(&server);
    let found = account.documents(&DocumentFilter::default()).await.unwrap();
    let before = server.count();
    let error = account.content(&found.documents[0]).await.unwrap_err();
    assert_eq!(error.status(), "unexpected_answer");
    assert_eq!(server.count() - before, 5);
}
