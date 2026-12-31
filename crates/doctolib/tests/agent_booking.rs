//! End-to-end tests for MCP tools that access the user's account.
#![cfg(not(windows))]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rmcp::RoleClient;
use rmcp::ServiceExt as _;
use rmcp::model::{CallToolRequest, CallToolRequestParams};
use rmcp::service::{PeerRequestOptions, RunningService};
use rmcp::transport::TokioChildProcess;
use serde_json::{Value, json};

use support::{practice, practice_that_ends};

struct Session {
    client: RunningService<RoleClient, ()>,
    _home: tempfile::TempDir,
}

impl Session {
    /// Starts a server with the given settings.
    async fn start(url: &str, settings: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("doctolib");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), settings).unwrap();
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_doctolib"));
        for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("DOCTOLIB_")) {
            command.env_remove(name);
        }
        command
            .arg("mcp")
            .env("XDG_STATE_HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("DOCTOLIB_BASE_URL", url)
            .env("DOCTOLIB_NO_KEYCHAIN", "1")
            .env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
        let transport = TokioChildProcess::new(command).unwrap();
        Self {
            client: ().serve(transport).await.unwrap(),
            _home: home,
        }
    }

    /// Calls a tool and returns its result or error.
    async fn call(&self, tool: &'static str, arguments: Value) -> Value {
        let arguments = arguments.as_object().unwrap().clone();
        let params = CallToolRequestParams::new(tool).with_arguments(arguments);
        let result = self.client.call_tool(params).await.unwrap();
        let text = &result.content[0].as_text().unwrap().text;
        result
            .structured_content
            .unwrap_or_else(|| serde_json::from_str(text).unwrap())
    }
}

const ON: &str = "agent_booking = true\n";

fn order(more: &Value) -> Value {
    let mut order = json!({ "url": "/x/praxis-muster", "time": "2099-01-20 09:00" });
    let more = more.as_object().unwrap().clone();
    order.as_object_mut().unwrap().extend(more);
    order
}

#[tokio::test(flavor = "multi_thread")]
async fn books_and_cancels() {
    // Doctolib ends the session before each change.
    let ends = Arc::new(AtomicBool::new(true));
    let (url, state) = practice_that_ends(false, false, Arc::clone(&ends)).await;
    let session = Session::start(&url, ON).await;
    let found = session.call("doctolib_people", json!({})).await;
    let person = json!({ "name": "Erika", "account_holder": true, "insurance": null, "age": null });
    assert_eq!(found["people"], json!([person]));
    let booked = session.call("doctolib_book", order(&json!({}))).await;
    assert_eq!(booked["booked"], true, "{booked}");
    assert_eq!(booked["appointment"]["id"], "7");
    assert_eq!(booked["plan"]["name"], "Praxis Muster");
    assert_eq!(*state.lock().unwrap(), (1, false, true));

    let which = json!({ "appointment": "7", "preview": true });
    let shown = session.call("doctolib_cancel", which).await;
    assert_eq!(
        (&shown["canceled"], &shown["late"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(*state.lock().unwrap(), (1, false, true));
    ends.store(true, Ordering::Relaxed);
    let which = json!({ "appointment": "7", "reason": "not_needed" });
    let done = session.call("doctolib_cancel", which).await;
    assert_eq!(done["canceled"], true, "{done}");
    assert_eq!(*state.lock().unwrap(), (1, false, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_and_cancels() {
    let (url, state) = practice(false, false).await;
    let session = Session::start(&url, ON).await;
    let order = order(&json!({ "url": "/x/on-request" }));
    let done = session.call("doctolib_book", order).await;
    assert_eq!(done["booked"], true, "{done}");
    assert_eq!(done["plan"]["on_request"], true);
    assert_eq!(done["appointment"]["pending"], true);
    assert_eq!(*state.lock().unwrap(), (1, false, true));
    let which = json!({ "appointment": "7", "country": "de" });
    let done = session.call("doctolib_cancel", which).await;
    assert_eq!(done["canceled"], true, "{done}");
    assert_eq!(*state.lock().unwrap(), (1, false, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_what_it_would_book() {
    let (url, state) = practice(false, true).await;
    let session = Session::start(&url, ON).await;
    let missing = session.call("doctolib_book", order(&json!({}))).await;
    assert_eq!(missing["status"], "address_missing");
    let wrong = order(&json!({ "address": "Musterstadt" }));
    let wrong = session.call("doctolib_book", wrong).await;
    assert_eq!(wrong["status"], "invalid_input");
    let preview = json!({ "address": "Musterweg 1, 12345 Musterstadt", "preview": true });
    let shown = session.call("doctolib_book", order(&preview)).await;
    assert_eq!(
        (&shown["booked"], &shown["appointment"]),
        (&json!(false), &json!(null))
    );
    assert_eq!(shown["plan"]["patient_address"]["city"], "Musterstadt");
    // Nothing was booked and the reservation was released.
    assert_eq!(*state.lock().unwrap(), (0, false, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn stops_when_the_client_cancels_the_call() {
    let (url, state) = practice(false, false).await;
    let session = Session::start(&url, ON).await;
    let arguments = order(&json!({})).as_object().unwrap().clone();
    let params = CallToolRequestParams::new("doctolib_book").with_arguments(arguments);
    let request = CallToolRequest::new(params).into();
    let options = PeerRequestOptions::no_options();
    let call = session.client.send_cancellable_request(request, options);
    let call = call.await.unwrap();
    while !state.lock().unwrap().1 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    call.cancel(None).await.unwrap();
    // The reservation is released.
    while state.lock().unwrap().1 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    session.client.cancel().await.unwrap();
    assert_eq!(*state.lock().unwrap(), (0, false, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_nothing_without_permission() {
    let (url, state) = practice(false, false).await;
    let session = Session::start(&url, "agent_login = true\n").await;
    let refused = session.call("doctolib_book", order(&json!({}))).await;
    assert_eq!(refused["status"], "not_enabled");
    let text = refused["error"].as_str().unwrap();
    assert!(text.contains("agent_booking on"), "{text}");
    let which = json!({ "appointment": "7" });
    let refused = session.call("doctolib_cancel", which).await;
    assert_eq!(refused["status"], "not_enabled");
    assert_eq!(*state.lock().unwrap(), (0, false, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_documents_only_with_permission() {
    let (url, _) = practice(false, false).await;
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("files");
    let mia = json!({ "person": "Mia" });
    let save = json!({ "ids": ["1a2b3c4d-1"], "directory": directory });

    let session = Session::start(&url, ON).await;
    for (tool, arguments) in [
        ("doctolib_documents", mia.clone()),
        ("doctolib_download_documents", save.clone()),
    ] {
        let refused = session.call(tool, arguments).await;
        assert_eq!(refused["status"], "not_enabled", "{refused}");
    }
    assert!(!directory.exists());

    let session = Session::start(&url, "agent_documents = true\n").await;
    let found = session.call("doctolib_documents", mia).await;
    assert_eq!(found["documents"][0]["unread"], true, "{found}");
    let saved = session.call("doctolib_download_documents", save).await;
    let path = saved["files"][0]["path"].as_str().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"%PDF-1.7");
    let wrong = json!({ "ids": ["1a2b3c4d-1"], "directory": "files" });
    let wrong = session.call("doctolib_download_documents", wrong).await;
    assert_eq!(wrong["status"], "invalid_input");
}
