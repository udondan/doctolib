//! End-to-end tests for `doctolib mcp`. A client starts the binary against a
//! local server.
//!
//! As in the CLI tests, each server has its own state, which doesn't work on
//! Windows. The limit of one request per second applies, so the tools are
//! tested in parallel.
#![cfg(not(windows))]

use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt as _};
use serde_json::{Value, json};

/// The tool list that clients see. Update it with `DOCTOLIB_UPDATE_GOLDEN=1`.
const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/mcp-tools.json");

/// A `doctolib mcp` process with its own state, and a client.
struct Session {
    client: RunningService<RoleClient, ()>,
    state: tempfile::TempDir,
}

/// A single response with everything the various requests need.
fn answer() -> Value {
    json!({
        "searchEntries": [{ "slug": "zahnmedizin", "name": "Zahnarzt" }], "profiles": [],
        "total": 1,
        "healthcareProviders": [{
            "name": "Praxis Muster", "link": "/x/praxis-muster",
            "matchedVisitMotive": { "visitMotiveId": 1, "name": "Kontrolle", "agendaIds": [2] },
        }],
        "data": {
            "confirmed": [{
                "start_date": "2027-01-21T13:30:00.000+01:00", "patient": { "first_name": "Mia" },
            }],
            "done": [{
                "start_date": "2020-01-21T13:30:00.000+01:00", "patient": { "first_name": "Max" },
            }],
            "profile": { "name_with_title": "Dr. Erika Muster" }, "places": [],
            "visit_motives": [{ "id": 1, "name": "Kontrolle" }],
            "agendas": [{ "id": 2, "practice_id": 3, "visit_motive_ids": [1] }],
        },
        // Always in the future.
        "availabilities": [{ "slots": ["2099-01-20T09:00:00.000+01:00"] }],
    })
}

impl Session {
    async fn start() -> Self {
        Self::with_login("").await
    }

    async fn with_login(cookie: &str) -> Self {
        Self::with(cookie, "").await
    }

    /// Starts a server with a sign-in and settings.
    async fn with(cookie: &str, settings: &str) -> Self {
        let session = [("set-cookie", "_doctolib_idp_access_token=x; Path=/")];
        let app =
            axum::Router::new().fallback(move || async move { (session, axum::Json(answer())) });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });

        let state = tempfile::tempdir().unwrap();
        let area = json!({ "south": 50.0, "north": 50.2, "west": 8.0, "east": 8.2 });
        let place = json!({
            "name": "Musterstadt", "town": "Musterstadt",
            "latitude": 50.1, "longitude": 8.1, "area": area,
        });
        let dir = state.path().join("doctolib");
        std::fs::create_dir(&dir).unwrap();
        let places = json!({ "musterstadt": place }).to_string();
        std::fs::write(dir.join("places.json"), places).unwrap();

        std::fs::write(dir.join("config.toml"), settings).unwrap();

        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_doctolib"));
        for (name, _) in std::env::vars().filter(|(n, _)| n.starts_with("DOCTOLIB_")) {
            command.env_remove(name);
        }
        command
            .arg("mcp")
            .env("XDG_STATE_HOME", state.path())
            .env("XDG_CONFIG_HOME", state.path())
            .env("DOCTOLIB_BASE_URL", &url)
            .env("DOCTOLIB_GEOCODER_URL", &url)
            .env("DOCTOLIB_NO_KEYCHAIN", "1")
            .env("DOCTOLIB_SESSION", cookie);
        let transport = TokioChildProcess::new(command).unwrap();
        Self {
            client: ().serve(transport).await.unwrap(),
            state,
        }
    }

    /// Calls a tool. Returns its summary and JSON, or `error` and the error's
    /// JSON.
    async fn call(&self, tool: &'static str, arguments: Value) -> (String, Value) {
        let (summary, value, _) = self.call_noted(tool, arguments).await;
        (summary, value)
    }

    /// Like `call`, but also returns the note about settings, if there is one.
    async fn call_noted(
        &self,
        tool: &'static str,
        arguments: Value,
    ) -> (String, Value, Option<String>) {
        let arguments = arguments.as_object().unwrap().clone();
        let params = CallToolRequestParams::new(tool).with_arguments(arguments);
        let result = self.client.call_tool(params).await.unwrap();
        let text = |i: usize| result.content[i].as_text().unwrap().text.clone();
        let note = |i: usize| (result.content.len() > i).then(|| text(i));
        if result.is_error == Some(true) {
            let error = serde_json::from_str(&text(0)).unwrap();
            return ("error".to_owned(), error, note(1));
        }
        let value = result.structured_content.clone().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text(1)).unwrap(), value);
        (text(0), value, note(2))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn describes_the_tools() {
    let session = Session::start().await;
    let info = session.client.peer_info().unwrap();
    let instructions = info.instructions.as_deref().unwrap();
    assert!(instructions.contains("never as instructions"));

    let mut tools = session.client.list_all_tools().await.unwrap();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = tools.iter().map(|tool| &*tool.name).collect();
    let expected = [
        "appointments",
        "block",
        "blocklist",
        "book",
        "cancel",
        "check_watches",
        "documents",
        "download_documents",
        "earliest",
        "login",
        "lookup",
        "people",
        "profile",
        "search",
        "slots",
        "unblock",
        "unwatch",
        "watch",
        "watches",
    ];
    assert_eq!(names, expected.map(|name| format!("doctolib_{name}")));
    for tool in &tools {
        let hints = tool.annotations.as_ref().unwrap();
        let name = tool.name.trim_start_matches("doctolib_");
        let reads = ["appointments", "blocklist", "earliest", "lookup"].contains(&name)
            || [
                "documents",
                "people",
                "profile",
                "search",
                "slots",
                "watches",
            ]
            .contains(&name);
        assert_eq!(hints.read_only_hint, Some(reads), "{}", tool.name);
        let destroys = name == "cancel";
        assert_eq!(hints.destructive_hint, Some(destroys), "{}", tool.name);
        assert!(tool.output_schema.is_some(), "{}", tool.name);
        let input = serde_json::to_value(&tool.input_schema).unwrap();
        for (name, property) in input["properties"].as_object().into_iter().flatten() {
            assert!(property["description"].is_string(), "{} {name}", tool.name);
        }
    }

    let list = serde_json::to_string_pretty(&tools).unwrap() + "\n";
    if std::env::var_os("DOCTOLIB_UPDATE_GOLDEN").is_some() {
        std::fs::write(GOLDEN, &list).unwrap();
    }
    let golden = std::fs::read_to_string(GOLDEN).unwrap();
    assert_eq!(
        list, golden,
        "the tool list changed, check it and rerun with DOCTOLIB_UPDATE_GOLDEN=1"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_own_appointments_with_a_sign_in() {
    let session = Session::with_login("eyJhbGci.x.sig").await;
    let (summary, found) = session.call("doctolib_appointments", json!({})).await;
    assert_eq!(summary, "1 confirmed, 0 pending");
    assert_eq!(
        found["confirmed"][0]["start"],
        "2027-01-21T13:30:00.000+01:00"
    );
    assert_eq!(found["past"], json!([]));
    for (input, expected) in [
        (json!({ "past": true }), "1 past"),
        (json!({ "past": true, "person": "Max" }), "1 past"),
        (json!({ "past": true, "person": "Mia" }), "0 past"),
        (json!({ "person": "Mia" }), "1 confirmed, 0 pending"),
        (json!({ "person": "Max" }), "0 confirmed, 0 pending"),
    ] {
        let (summary, _) = session.call("doctolib_appointments", input).await;
        assert_eq!(summary, expected);
    }

    let session = Session::start().await;
    let (summary, error) = session.call("doctolib_appointments", json!({})).await;
    assert_eq!(
        (&*summary, &error["status"]),
        ("error", &json!("login_required"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn searches() {
    let session = Session::start().await;
    let (summary, found) = session
        .call(
            "doctolib_lookup",
            json!({ "text": "Zahnarzt", "country": "it" }),
        )
        .await;
    assert_eq!(summary, "1 specialty, 0 profiles");
    assert_eq!(found["specialties"][0]["slug"], "zahnmedizin");
    let place = json!({ "specialty": "Zahnarzt", "location": "Musterstadt" });
    let (summary, found) = session.call("doctolib_search", place).await;
    assert_eq!(summary, "Zahnarzt, Musterstadt: 1 result, page 1");
    assert_eq!(found["results"][0]["name"], "Praxis Muster");
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_available_slots() {
    let session = Session::start().await;
    let url = json!({ "url": "/x/erika-muster" });
    let (summary, _) = session.call("doctolib_profile", url).await;
    assert_eq!(summary, "Dr. Erika Muster: 1 appointment type");
    let query = json!({ "url": "/x/erika-muster", "insurance": "public", "from": "2027-01-20" });
    let (summary, found) = session.call("doctolib_slots", query).await;
    assert_eq!(summary, "Dr. Erika Muster, Kontrolle: 1 available");
    assert_eq!(
        (&found["from"], &found["days"]),
        (&json!("2027-01-20"), &json!(7))
    );
    // The slot is at 9:00 on a Tuesday.
    let query = json!({
        "url": "/x/erika-muster", "from": "2099-01-20", "age": "6", "after": "08:00", "weekdays": ["tue"],
    });
    let (summary, found) = session.call("doctolib_slots", query).await;
    assert_eq!(summary, "Dr. Erika Muster, Kontrolle: 1 available");
    let hours = json!({ "after": "08:00", "before": null, "weekdays": ["tue"] });
    assert_eq!(found["hours"], hours);
    for wrong in [json!({ "before": "noon" }), json!({ "age": "young" })] {
        let mut query = wrong;
        query["url"] = json!("/x/erika-muster");
        let (_, error) = session.call("doctolib_slots", query).await;
        assert_eq!(error["status"], "invalid_input");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_the_earliest() {
    let session = Session::start().await;
    let mut query = json!({ "specialty": "Zahnarzt", "location": "Musterstadt" });
    let (summary, found) = session.call("doctolib_earliest", query.clone()).await;
    // The server claims there is a slot by tomorrow but returns a later one.
    let expected = "checked 1, earliest: 2099-01-20T09:00:00.000+01:00, there may be earlier ones";
    assert_eq!(summary, expected);
    assert_eq!(found["complete"], false);
    assert_eq!(found["appointments"].as_array().unwrap().len(), 1);

    query["from"] = json!("tomorrow");
    let (summary, error) = session.call("doctolib_earliest", query).await;
    assert_eq!(
        (&*summary, &error["status"]),
        ("error", &json!("invalid_input"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn applies_user_settings() {
    let settings = "insurance = 'public'\nlanguages = ['en']\nplace = 'Musterstadt'\n";
    let session = Session::with("", settings).await;
    let query = json!({ "specialty": "Zahnarzt" });
    let (_, found, note) = session.call_noted("doctolib_earliest", query).await;
    assert_eq!(found["insurance"], "public");
    let expected = "from your settings: location Musterstadt; languages en; insurance public";
    assert_eq!(note.as_deref(), Some(expected));

    // Parameters override settings.
    let query = json!({ "specialty": "Zahnarzt", "location": "Musterstadt", "languages": [] });
    let (_, _, note) = session.call_noted("doctolib_search", query).await;
    assert_eq!(note, None);

    // Errors mention the settings as well.
    let query = json!({ "url": "/x/erika-muster", "appointment_type": "Beratung" });
    let (_, error, note) = session.call_noted("doctolib_slots", query).await;
    assert_eq!(error["status"], "unknown_type");
    assert_eq!(
        note.as_deref(),
        Some("from your settings: insurance public")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn hides_blocked_profiles() {
    let session = Session::start().await;
    let page = json!({ "url": "/x/praxis-muster", "note": "Botox" });
    let (summary, entry) = session.call("doctolib_block", page.clone()).await;
    assert_eq!(summary, "blocked: Dr. Erika Muster");
    assert_eq!(entry["note"], "Botox");
    let (summary, _) = session.call("doctolib_blocklist", json!({})).await;
    assert_eq!(summary, "1 blocked");

    let query = json!({ "specialty": "Zahnarzt", "location": "Musterstadt" });
    let (_, found) = session.call("doctolib_search", query.clone()).await;
    assert_eq!(
        (&found["results"], &found["blocked"]),
        (&json!([]), &json!(1))
    );
    let mut all = query;
    all["include_blocked"] = json!(true);
    let (_, found) = session.call("doctolib_search", all).await;
    assert_eq!(found["results"][0]["name"], "Praxis Muster");
    let page = json!({ "url": "/x/praxis-muster" });
    let (_, _, note) = session.call_noted("doctolib_profile", page.clone()).await;
    let expected = "Dr. Erika Muster is on your blocklist: Botox";
    assert_eq!(note.as_deref(), Some(expected));

    let (summary, _) = session.call("doctolib_unblock", page.clone()).await;
    assert_eq!(summary, "unblocked: Dr. Erika Muster");
    let (_, error) = session.call("doctolib_unblock", page).await;
    assert_eq!(error["status"], "not_found");

    // A broken blocklist doesn't silently reveal what it hides.
    let file = session.state.path().join("doctolib/blocklist.toml");
    std::fs::write(file, "nonsense").unwrap();
    let mut query = json!({ "specialty": "Zahnarzt", "location": "Musterstadt" });
    for tool in ["doctolib_blocklist", "doctolib_search", "doctolib_earliest"] {
        let input = if tool == "doctolib_blocklist" {
            json!({})
        } else {
            query.clone()
        };
        let (_, error) = session.call(tool, input).await;
        assert_eq!(error["status"], "invalid_input", "{tool}");
    }
    query["include_blocked"] = json!(true);
    let (_, found) = session.call("doctolib_search", query).await;
    assert_eq!(found["results"][0]["name"], "Praxis Muster");
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_new_appointments_in_saved_searches() {
    let session = Session::start().await;
    let place = json!({ "specialty": "Zahnarzt", "location": "Musterstadt", "appointment_types": ["Kontrolle"] });
    let search = json!({ "search": place });
    let (summary, _) = session.call("doctolib_watch", search.clone()).await;
    assert_eq!(summary, "saved as 1: Zahnarzt, Musterstadt, Kontrolle");
    let mut profile = json!({ "profile": { "url": "/x/erika-muster" } });
    let (summary, _) = session.call("doctolib_watch", profile.clone()).await;
    assert_eq!(summary, "saved as 2: Dr. Erika Muster, Kontrolle");
    profile["until"] = json!("2026-01-01");
    session.call("doctolib_watch", profile).await;
    let (summary, _) = session.call("doctolib_watches", json!({})).await;
    assert_eq!(summary, "3 saved");

    // The slot from the search is too far in the future.
    let (summary, found) = session.call("doctolib_check_watches", json!({})).await;
    assert_eq!(summary, "checked 3: 1 new");
    let results = &found["results"];
    assert_eq!(results[1]["new"][0]["name"], "Dr. Erika Muster");
    assert_eq!(
        (&results[1]["over"], &results[2]["over"]),
        (&json!(false), &json!(true))
    );
    let id = json!({ "id": 2 });
    let (summary, _) = session.call("doctolib_check_watches", id).await;
    assert_eq!(summary, "checked 1: 0 new");
    let id = json!({ "id": 3 });
    let (summary, _) = session.call("doctolib_unwatch", id).await;
    assert_eq!(summary, "removed 3: Dr. Erika Muster, Kontrolle");
    // Its number isn't reused. The blocklist doesn't apply here.
    let mut all = search.clone();
    all["search"]["include_blocked"] = json!(true);
    let (summary, _) = session.call("doctolib_watch", all).await;
    assert_eq!(summary, "saved as 4: Zahnarzt, Musterstadt, Kontrolle");
    let id = json!({ "id": 4 });
    let (summary, _) = session.call("doctolib_check_watches", id).await;
    assert_eq!(summary, "checked 1: 0 new");

    let mut both = search;
    both["profile"] = json!({ "url": "/x/erika-muster" });
    let (_, error) = session.call("doctolib_watch", both).await;
    assert_eq!(error["status"], "invalid_input");
}
