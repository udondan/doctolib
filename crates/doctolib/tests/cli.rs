//! Runs the built binary against a local server.
//!
//! `XDG_STATE_HOME` gives each test its own state. Windows ignores it, so
//! these tests don't run there.
#![cfg(not(windows))]

mod support;

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use serde_json::{Value, json};

use support::practice;

fn command(state: &Path, url: &str, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_doctolib"));
    for (name, _) in std::env::vars().filter(|(n, _)| n.starts_with("DOCTOLIB_")) {
        command.env_remove(name);
    }
    command
        .args(args)
        .env_remove("COMPLETE")
        // Keep it away from real browser profiles, too.
        .env("HOME", state)
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", state.join("config"))
        .env("DOCTOLIB_BASE_URL", url)
        .env("DOCTOLIB_GEOCODER_URL", url)
        // Tests must never touch the machine's keychain.
        .env("DOCTOLIB_NO_KEYCHAIN", "1")
        .env("DOCTOLIB_LANG", "en");
    command
}

/// Runs the binary without a server.
fn offline(args: &[&str]) -> Output {
    let state = tempfile::tempdir().unwrap();
    command(state.path(), "http://127.0.0.1:1", args)
        .output()
        .unwrap()
}

/// Runs the binary while the test's server keeps responding.
async fn run(mut command: Command) -> Output {
    tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap()
}

/// A server with a single response, which records the time of each request.
async fn serve(status: StatusCode, body: Value) -> (String, Arc<Mutex<Vec<Instant>>>) {
    let times = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&times);
    let app = axum::Router::new().fallback(move || async move {
        seen.lock().unwrap().push(Instant::now());
        (status, axum::Json(body))
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, times)
}

fn dentist() -> Value {
    json!({ "searchEntries": [{ "slug": "zahnmedizin", "name": "Zahnarzt" }], "profiles": [] })
}

#[test]
fn accepts_paths_that_are_not_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let state = tempfile::tempdir().unwrap();
    let args = ["documents", "download", "--to"];
    let mut command = command(state.path(), "http://127.0.0.1:1", &args);
    let output = command.arg(OsStr::from_bytes(b"\xff")).output().unwrap();
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["status"], "invalid_input");
}

#[test]
fn prints_the_version() {
    let output = offline(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("doctolib {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn rejects_unusable_arguments() {
    assert_eq!(offline(&[]).status.code(), Some(2));
    assert_eq!(offline(&["--unknown"]).status.code(), Some(2));
}

#[test]
fn speaks_the_language_of_the_site() {
    let state = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let mut command = command(state.path(), "http://127.0.0.1:1", args);
        let output = command.env_remove("DOCTOLIB_LANG").output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let text = ["-o", "text", "watch"];
    let (_, out, _) = run(&text);
    assert_eq!(out, "Keine gespeicherten Suchen.\n");
    let (_, out, _) = run(&[&["--country", "fr"][..], &text].concat());
    assert_eq!(out, "Aucune recherche enregistrée.\n");
    let (_, out, _) = run(&[&["--lang", "it"][..], &text].concat());
    assert_eq!(out, "Nessuna ricerca salvata.\n");

    let (code, out, error) = run(&["watch", "--help"]);
    assert_eq!((code, &*error), (Some(0), ""));
    assert!(out.starts_with("Suchen speichern"), "{out}");
    let (code, out, error) = run(&["--unknown"]);
    assert_eq!((code, &*out), (Some(2), ""));
    assert!(error.starts_with("Fehler: Unbekanntes Argument"), "{error}");
    let (code, _, error) = run(&[]);
    assert_eq!(code, Some(2));
    assert!(error.contains("\nAufruf: doctolib "), "{error}");

    // The setting applies to messages in JSON too, but not to the status.
    run(&["config", "set", "lang", "fr"]);
    let (_, _, error) = run(&["watch", "remove", "3"]);
    let error: Value = serde_json::from_str(&error).unwrap();
    assert_eq!(error["status"], "not_found");
    let message = error["error"].as_str().unwrap();
    assert!(message.starts_with("introuvable : "), "{message}");
}

#[test]
fn completes_in_the_shell() {
    let script = offline(&["completion", "zsh"]);
    assert!(script.status.success());
    assert!(
        String::from_utf8(script.stdout)
            .unwrap()
            .contains("doctolib")
    );

    let state = tempfile::tempdir().unwrap();
    let words = ["--", "doctolib", "ear"];
    let output = command(state.path(), "http://127.0.0.1:1", &words)
        .env("COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", "1")
        .output()
        .unwrap();
    let words = String::from_utf8(output.stdout).unwrap();
    assert!(words.contains("earliest"), "{words}");
}

#[test]
fn keeps_settings() {
    let state = tempfile::tempdir().unwrap();
    let doctolib = |args: &[&str]| {
        let mut command = command(state.path(), "http://127.0.0.1:1", args);
        let output = command.output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (text(output.stdout), text(output.stderr))
    };
    let (path, _) = doctolib(&["config", "path"]);
    let file = state.path().join("config/doctolib/config.toml");
    assert_eq!(path.trim_end(), file.display().to_string());
    doctolib(&["config", "set", "country", "fr"]);
    doctolib(&["config", "set", "insurance", "private"]);
    doctolib(&["config", "set", "output", "text"]);
    let (shown, _) = doctolib(&["config"]);
    assert!(
        shown.starts_with("country          fr  (file)\n"),
        "{shown}"
    );

    // Germany has insurance types, and the country option takes precedence.
    let slots = ["--country", "de", "slots", "/x/erika-muster"];
    let (_, error) = doctolib(&slots);
    let note = "from your settings: insurance private\n";
    assert!(error.starts_with(note), "{error}");
    // France has none.
    let (_, error) = doctolib(&slots[2..]);
    assert!(error.starts_with("error: "), "{error}");
    let ignored = ["-o", "text", "--no-config", "slots", "/x/erika-muster"];
    let (_, error) = doctolib(&ignored);
    assert!(error.starts_with("error: "), "{error}");
    for gender in ["female", "male"] {
        let (_, error) = doctolib(&["earliest", "dentiste", "--gender", gender]);
        assert!(error.contains("no location specified"), "{error}");
    }

    // Commands report a broken file instead of ignoring it, and its path can
    // still be printed.
    std::fs::write(&file, "country = 'at'").unwrap();
    assert_eq!(doctolib(&["config", "path"]).0, path);
    for args in [&["config"][..], &["-o", "text", "lookup", "x"]] {
        let (_, error) = doctolib(args);
        assert!(error.contains("is not a valid settings file"), "{error}");
    }
}

#[test]
fn reports_a_log_it_cannot_write() {
    let state = tempfile::tempdir().unwrap();
    for (level, message) in [
        ("doctolib=loud", "error: invalid DOCTOLIB_LOG"),
        ("debug", "error: can't open the log file"),
    ] {
        let args = ["-o", "text", "lookup", "x"];
        let output = command(state.path(), "http://127.0.0.1:1", &args)
            .env("DOCTOLIB_LOG", level)
            .env("DOCTOLIB_LOG_FILE", state.path().join("missing/log"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.starts_with(message), "{stderr}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn processes_share_the_rate_limit() {
    let state = tempfile::tempdir().unwrap();
    let (url, times) = serve(StatusCode::OK, dentist()).await;
    let file = state.path().join("doctolib.log");
    let start = |args: &[&str]| {
        let mut command = command(state.path(), &url, args);
        command.env("DOCTOLIB_LOG_FILE", &file);
        run(command)
    };
    let (json, text) = tokio::join!(
        start(&["lookup", "Geheim"]),
        start(&["-vv", "-o", "text", "lookup", "Geheim"])
    );
    let found: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(found["specialties"][0]["slug"], "zahnmedizin");
    assert_eq!(text.stdout, b"zahnmedizin  Zahnarzt\n");
    let log = String::from_utf8(text.stderr).unwrap();
    assert!(
        log.contains("autocomplete") && !log.contains("Geheim"),
        "{log}"
    );
    // The two logs have different timestamps.
    let file = std::fs::read_to_string(file).unwrap();
    assert!(file.contains("autocomplete"), "{file}");
    let times = times.lock().unwrap();
    let gap = times[1].duration_since(times[0]);
    assert!(gap > Duration::from_millis(700), "{gap:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_blocks_other_processes() {
    let state = tempfile::tempdir().unwrap();
    let (url, times) = serve(StatusCode::FORBIDDEN, json!({})).await;
    for _ in 0..2 {
        let output = run(command(state.path(), &url, &["lookup", "x"])).await;
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["status"], "blocked");
        assert!(error["retry_after"].is_string());
    }
    assert_eq!(times.lock().unwrap().len(), 1);
}

/// Runs a command in text mode with the same response for every request.
async fn text(answer: Value, args: &[&str]) -> String {
    let state = tempfile::tempdir().unwrap();
    let (url, _) = serve(StatusCode::OK, answer).await;
    let output = run(command(
        state.path(),
        &url,
        &[&["-o", "text"], args].concat(),
    ))
    .await;
    String::from_utf8([output.stdout, output.stderr].concat()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn searches_and_shows_profiles() {
    // Every request returns a search result, which contains no location.
    let args = ["search", "zahnmedizin", "Musterstadt", "--language", "en"];
    let printed = text(dentist(), &args).await;
    assert!(
        printed.starts_with("error: unexpected response from /search"),
        "{printed}"
    );

    let state = tempfile::tempdir().unwrap();
    let area = json!({ "south": 50.0, "north": 50.2, "west": 8.0, "east": 8.2 });
    let place = json!({ "name": "Musterstadt", "town": "Musterstadt", "latitude": 50.1, "longitude": 8.1, "area": area });
    let places = json!({ "musterstadt": place }).to_string();
    std::fs::create_dir(state.path().join("doctolib")).unwrap();
    std::fs::write(state.path().join("doctolib/places.json"), places).unwrap();
    let answer = json!({
        "searchEntries": [{ "slug": "zahnmedizin", "name": "Zahnarzt" }], "profiles": [],
        "total": 0, "healthcareProviders": [],
    });
    let (url, _) = serve(StatusCode::OK, answer).await;
    let args = ["-o", "text", "search", "Zahnarzt", "Musterstadt"];
    let args = [&args[..], &["--include-blocked"]].concat();
    let output = run(command(state.path(), &url, &args)).await;
    assert_eq!(output.stdout, b"Zahnarzt, Musterstadt: 0 results, page 1\n");
    let args = [
        "-o",
        "text",
        "watch",
        "add",
        "Zahnarzt / Zahnmedizin",
        "Musterstadt",
    ];
    let output = run(command(state.path(), &url, &args)).await;
    assert!(output.stdout.starts_with(b"Saved as 1: Zahnarzt"));
    let args = ["-o", "text", "earliest", "Zahnarzt", "Musterstadt"];
    let output = run(command(state.path(), &url, &args)).await;
    let printed = String::from_utf8(output.stdout).unwrap();
    assert!(
        printed.starts_with("Zahnarzt, Musterstadt: checked 0 of 0\n"),
        "{printed}"
    );

    let data = json!({
        "profile": { "name_with_title": "Dr. Erika Muster" },
        "places": [], "visit_motives": [], "agendas": [],
    });
    let printed = text(json!({ "data": data }), &["profile", "/x/erika-muster"]).await;
    assert!(printed.starts_with("Dr. Erika Muster\n"), "{printed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_available_slots() {
    // A single response that works as both a profile and a list of slots.
    let answer = json!({
        "data": {
            "profile": { "name_with_title": "Dr. Erika Muster" }, "places": [],
            "visit_motives": [{ "id": 1, "name": "Kontrolle" }],
            "agendas": [{ "id": 2, "practice_id": 3, "visit_motive_ids": [1] }],
        },
        "availabilities": [{ "slots": ["2027-01-20T09:00:00.000+01:00"] }],
    });
    for insurance in ["public", "private"] {
        let args = [
            "slots",
            "/x/erika-muster",
            "--from",
            "2027-01-20",
            "--insurance",
            insurance,
        ];
        let printed = text(answer.clone(), &args).await;
        assert!(
            printed.contains("Kontrolle\n  2027-01-20 09:00\n"),
            "{printed}"
        );
    }
    // That's a Wednesday.
    let args = ["slots", "/x/erika-muster", "--from", "2027-01-20"];
    let hours = ["--weekday", "wed,do", "--after", "9"];
    let printed = text(answer.clone(), &[&args[..], &hours].concat()).await;
    let expected = "Kontrolle\n  only from 09:00 on wed, thu\n  2027-01-20 09:00\n";
    assert!(printed.contains(expected), "{printed}");
    let printed = text(
        answer,
        &[&args[..], &hours[2..], &["--weekday", "fri"]].concat(),
    )
    .await;
    assert!(printed.contains("nothing available"), "{printed}");
    for wrong in [["--after", "noon"], ["--weekday", "x"], ["--age", "x"]] {
        let output = offline(&[&args[..], &wrong].concat());
        assert_eq!(output.status.code(), Some(2), "{wrong:?}");
    }
}

#[test]
fn requires_a_sign_in_for_appointments() {
    for (args, status) in [
        (&["appointments"][..], "login_required"),
        (&["logout"], "keychain_error"),
        (&["login"], "invalid_input"),
        (&["--country", "fr", "appointments"], "login_required"),
        (&["login", "--from", "firefox"], "invalid_input"),
    ] {
        let output = offline(args);
        assert_eq!(output.status.code(), Some(1));
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["status"], status, "{args:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_own_appointments() {
    let state = tempfile::tempdir().unwrap();
    let answer = json!({ "data": { "confirmed": [{
        "start_date": "2027-01-21T13:30:00.000+01:00",
        "profile": { "name_with_title": "Dr. Erika Muster" },
        "patient": { "first_name": "Mia", "last_name": "Muster" },
        "practice": { "address": "Musterweg 1", "zipcode": "12345", "city": "Musterstadt" },
    }], "pending": [{ "id": 8, "start_date": "2027-01-22T13:30:00.000+01:00" }], "done": [{
        "start_date": "2020-01-21T13:30:00.000+01:00",
        "patient": { "first_name": "Max" },
    }] } });
    let app = axum::Router::new().fallback(move |uri: axum::http::Uri| async move {
        let mut answer = answer;
        // There are more upcoming appointments, but no more past ones.
        answer["data"]["has_next_page"] = json!(uri.query().is_none());
        let session = [("set-cookie", "_doctolib_idp_access_token=x; Path=/")];
        (session, axum::Json(answer))
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let mut command = command(state.path(), &url, &["-v", "-o", "text", "appointments"]);
    for (person, expected) in [("Max", "Past:\n\n  2020-01-21 13:30\n"), ("Mia", "No app")] {
        let args = ["-o", "text", "appointments", "--past", "--for", person];
        let mut past = self::command(state.path(), &url, &args);
        past.env("DOCTOLIB_SESSION", "eyJhbGci.Geheim.sig");
        let printed = String::from_utf8(run(past).await.stdout).unwrap();
        assert!(printed.starts_with(expected), "{printed}");
    }
    command.env("DOCTOLIB_SESSION", "eyJhbGci.Geheim.sig");
    let calendar = async |args: &[&str]| {
        let mut calendar = self::command(state.path(), &url, args);
        calendar.env("DOCTOLIB_SESSION", "eyJhbGci.Geheim.sig");
        let output = run(calendar).await;
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (text(output.stdout), text(output.stderr))
    };
    let (events, note) = calendar(&["-o", "ics", "appointments"]).await;
    assert_eq!(
        note,
        "You have more upcoming appointments on the website.\n"
    );
    let (past, note) = calendar(&["-o", "ics", "appointments", "--past"]).await;
    assert!(past.contains("DTSTART:20200121T123000Z\r\n"), "{past}");
    assert_eq!(note, "");
    for line in [
        "SUMMARY:Dr. Erika Muster (Mia Muster)",
        "LOCATION:Musterweg 1\\, 12345 Musterstadt",
        "UID:8@doctolib",
        "STATUS:TENTATIVE",
    ] {
        assert!(events.contains(&format!("{line}\r\n")), "{events}");
    }
    let (events, _) = calendar(&["-o", "ics", "appointments", "--times-only"]).await;
    assert!(
        events.contains("SUMMARY:Appointment") && !events.contains("Muster"),
        "{events}"
    );
    let (_, error) = calendar(&["appointments", "--times-only"]).await;
    assert!(error.contains("requires -o ics"), "{error}");
    let (_, error) = calendar(&["-o", "ics", "cancel", "8", "--yes"]).await;
    assert!(
        error.contains("only available for `appointments` and `book`"),
        "{error}"
    );
    let output = run(command).await;
    let printed = String::from_utf8(output.stdout).unwrap();
    assert!(
        printed.contains("2027-01-21 13:30\n  Dr. Erika Muster\n"),
        "{printed}"
    );
    let log = String::from_utf8(output.stderr).unwrap();
    assert!(
        log.contains("/auth/patient_de") && !log.contains("Geheim"),
        "{log}"
    );
}

#[test]
fn uses_the_firefox_session() {
    let state = tempfile::tempdir().unwrap();
    let profile = state.path().join(".mozilla/firefox/x.default");
    std::fs::create_dir_all(&profile).unwrap();
    let session =
        r#"{"cookies":[{"host":"www.doctolib.de","name":"KEYCLOAK_IDENTITY","value":"eyJ.x.y"}]}"#;
    let size = u32::try_from(session.len()).unwrap().to_le_bytes();
    let packed = lz4_flex::block::compress(session.as_bytes());
    let file = [&b"mozLz40\0"[..], &size, &packed].concat();
    std::fs::write(profile.join("sessionstore.jsonlz4"), file).unwrap();
    let args = ["login", "--from", "firefox"];
    let output = command(state.path(), "http://127.0.0.1:1", &args)
        .output()
        .unwrap();
    // The cookie was found, but saving it requires a keychain, which tests
    // don't have.
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["status"], "keychain_error");
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_other_countries() {
    let state = tempfile::tempdir().unwrap();
    let languages = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&languages);
    let answer = json!({ "searchEntries": [], "profiles": [], "data": {
        "profile": {}, "places": [], "visit_motives": [], "agendas": [],
    } });
    let app = axum::Router::new().fallback(move |headers: axum::http::HeaderMap| async move {
        let language = headers["accept-language"].to_str().unwrap()[..2].to_owned();
        seen.lock().unwrap().push(language);
        axum::Json(answer)
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let args = ["--country", "it", "lookup", "dentista"];
    assert!(
        run(command(state.path(), &url, &args))
            .await
            .status
            .success()
    );
    // The URL determines the country, which isn't the test server's.
    let args = ["profile", "https://www.doctolib.fr/x/erika-muster"];
    let output = run(command(state.path(), &url, &args)).await;
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["status"], "invalid_input");
    assert_eq!(*languages.lock().unwrap(), ["it"]);
    assert_eq!(
        offline(&["--country", "at", "lookup", "x"]).status.code(),
        Some(2)
    );
}

/// Runs a command with a sign-in and answers its prompt or interrupts it.
async fn answered(url: &str, args: &[&str], answer: Option<&str>) -> Output {
    let state = tempfile::tempdir().unwrap();
    let mut command = command(state.path(), url, args);
    command.env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    let answer = answer.map(str::to_owned);
    let run = move || {
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut errors = child.stderr.take().unwrap();
        let mut seen = Vec::new();
        while !seen.ends_with(b"[y/N] ") {
            let mut byte = [0];
            errors.read_exact(&mut byte).unwrap();
            seen.push(byte[0]);
        }
        if let Some(answer) = answer {
            stdin.write_all(answer.as_bytes()).unwrap();
        } else {
            // The signal handler is installed right after the prompt.
            std::thread::sleep(Duration::from_millis(500));
            let id = child.id().to_string();
            Command::new("kill").args(["-INT", &id]).status().unwrap();
        }
        let output = child.wait_with_output().unwrap();
        errors.read_to_end(&mut seen).unwrap();
        drop((stdin, state));
        Output {
            stderr: seen,
            ..output
        }
    };
    tokio::task::spawn_blocking(run).await.unwrap()
}

const BOOK: [&str; 5] = ["-o", "text", "book", "/x/praxis-muster", "2099-01-20 09:00"];

#[tokio::test(flavor = "multi_thread")]
async fn keeps_a_blocklist() {
    let (url, _) = practice(false, false).await;
    let state = tempfile::tempdir().unwrap();
    let doctolib = async |args: &[&str]| {
        let args = [&["-o", "text"], args].concat();
        let output = run(command(state.path(), &url, &args)).await;
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (text(output.stdout), text(output.stderr))
    };
    let page = "/x/praxis-muster?pid=practice-3";
    let (empty, _) = doctolib(&["block"]).await;
    assert_eq!(empty, "Your blocklist is empty.\n");
    let (done, _) = doctolib(&["block", page]).await;
    assert_eq!(done, "Blocked: Praxis Muster\n");
    // Block it again to add a note.
    doctolib(&["block", page, "--note", "Botox"]).await;
    let (list, _) = doctolib(&["block"]).await;
    let expected = format!("Praxis Muster\n  {url}/x/praxis-muster\n  note: Botox\n");
    assert_eq!(list, expected);
    let (_, note) = doctolib(&["profile", page]).await;
    assert_eq!(note, "Praxis Muster is on your blocklist: Botox\n");

    let (done, _) = doctolib(&["unblock", "praxis-muster"]).await;
    assert_eq!(done, "Unblocked: Praxis Muster\n");
    let (_, error) = doctolib(&["unblock", page]).await;
    assert!(error.contains("isn't on your blocklist"), "{error}");
    let file = state.path().join("config/doctolib/blocklist.toml");
    std::fs::write(&file, "nonsense").unwrap();
    let (_, error) = doctolib(&["block"]).await;
    assert!(error.contains("is invalid"), "{error}");
    let (shown, _) = doctolib(&["profile", page]).await;
    assert!(shown.starts_with("Praxis Muster\n"), "{shown}");
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_and_saves_documents() {
    let (url, _) = practice(false, false).await;
    let home = tempfile::tempdir().unwrap();
    let to = home.path().join("files");
    let to = to.to_str().unwrap();
    let doctolib = async |args: &[&str]| {
        let args = [&["-o", "text", "documents"], args].concat();
        let mut command = command(home.path(), &url, &args);
        command.env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
        let output = run(command).await;
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (text(output.stdout), text(output.stderr))
    };
    let mia = "1a2b3c4d  2027-01-31  prescription, Dr. Erika Muster, for Mia, unread\n";
    let (list, _) = doctolib(&[]).await;
    assert_eq!(list, format!("{mia}5e6f7a8b  soon  uploaded by you\n"));
    let (list, _) = doctolib(&["--for", "Mia", "--since", "2027-01-31"]).await;
    assert_eq!(list, mia);
    let (none, _) = doctolib(&["--kind", "invoice"]).await;
    assert_eq!(none, "No documents.\n");

    let name = "2027-01-31 prescription Dr Erika Muster 1a2b3c4d.pdf";
    let (saved, error) = doctolib(&["download", "1a2b", "--to", to]).await;
    assert_eq!(saved, format!("Saved: {to}/{name}\n"), "{error}");
    let file = home.path().join("files").join(name);
    assert_eq!(std::fs::read(&file).unwrap(), b"%PDF-1.7");
    let (again, _) = doctolib(&["download", "--unread", "--to", to]).await;
    assert_eq!(again, format!("Already exists: {to}/{name}\n"));
    let (none, _) = doctolib(&["download", "--kind", "invoice", "--to", to]).await;
    assert_eq!(none, "No documents.\n");
    let (_, error) = doctolib(&["download"]).await;
    assert!(error.contains("specify document IDs"), "{error}");
    let (_, error) = doctolib(&["download", "--all", "--to", to]).await;
    assert!(error.contains("this document has no file"), "{error}");
    let file = file.to_str().unwrap();
    let (_, error) = doctolib(&["download", "--all", "--to", file]).await;
    assert!(error.contains("can't write"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn prints_only_new_appointments() {
    let (url, _) = practice(false, false).await;
    let state = tempfile::tempdir().unwrap();
    let doctolib = async |url: &str, args: &[&str]| {
        let args = [&["-o", "text", "watch"], args].concat();
        let output = run(command(state.path(), url, &args)).await;
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (text(output.stdout), text(output.stderr))
    };
    let page = "/x/praxis-muster";
    let title = "Praxis Muster, Kontrolle";
    let none = ("No saved searches.\n".to_owned(), String::new());
    assert_eq!(doctolib(&url, &[]).await, none);
    let args = ["add", page, "--type", "Kontrolle", "--until", "2099-12-31"];
    let (saved, error) = doctolib(&url, &args).await;
    assert_eq!(saved, format!("Saved as 1: {title}\n"), "{error}");
    let (list, _) = doctolib(&url, &["list"]).await;
    assert_eq!(list, format!("1  {title}, until 2099-12-31\n"));

    let (new, _) = doctolib(&url, &["check"]).await;
    let expected = format!("1  {title}: 1 new\n  2099-01-20 09:00  {title}\n    {url}{page}\n");
    assert_eq!(new, expected);
    // No output at all, so that cron doesn't send an email.
    let nothing = (String::new(), String::new());
    assert_eq!(doctolib(&url, &["check", "1"]).await, nothing);
    let (failed, error) = doctolib("http://127.0.0.1:1", &["check"]).await;
    assert!(
        failed.starts_with(&format!("1  {title}: Doctolib is unavailable")),
        "{failed}"
    );
    assert!(error.contains("some saved searches"), "{error}");

    let (removed, _) = doctolib(&url, &["remove", "1"]).await;
    assert_eq!(removed, format!("Deleted 1: {title}\n"));
    for args in [&["remove", "1"][..], &["check", "1"]] {
        let (_, error) = doctolib(&url, args).await;
        assert!(error.contains("there is no saved search 1"), "{error}");
    }
    let (_, error) = doctolib(&url, &["add", page, "Musterstadt"]).await;
    assert!(error.contains("leave out the location"), "{error}");
    let file = state.path().join("doctolib/watches.json");
    std::fs::write(file, "nonsense").unwrap();
    let (_, error) = doctolib(&url, &[]).await;
    assert!(error.contains("is invalid"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn checks_a_saved_search_in_the_language_of_its_site() {
    let (url, _) = practice(false, false).await;
    let state = tempfile::tempdir().unwrap();
    let add = ["watch", "add", "/x/praxis-muster", "--type", "Kontrolle"];
    assert!(
        run(command(state.path(), &url, &add))
            .await
            .status
            .success()
    );
    let file = state.path().join("doctolib/watches.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let french = text.replace(r#""country": "de""#, r#""country": "fr""#);
    assert_ne!(text, french);
    std::fs::write(&file, french).unwrap();

    let mut check = command(state.path(), &url, &["-o", "text", "watch", "check"]);
    check.env_remove("DOCTOLIB_LANG");
    let text = String::from_utf8(run(check).await.stdout).unwrap();
    assert!(text.contains(": 1 nouveau\n  20/01/2099 09:00"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn books_only_after_confirmation() {
    let no = async {
        let (url, state) = practice(false, false).await;
        let output = answered(&url, &BOOK, Some("n\n")).await;
        assert_eq!(output.status.code(), Some(1));
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("Praxis Muster"), "{text}");
        assert!(text.contains("Nothing was booked"), "{text}");
        assert_eq!(*state.lock().unwrap(), (0, false, false));
    };
    let interrupted = async {
        let (url, state) = practice(false, false).await;
        let output = answered(&url, &BOOK, None).await;
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(*state.lock().unwrap(), (0, false, false));
    };
    let calendar = async {
        let (url, state) = practice(false, false).await;
        let args = [&["-o", "ics"], &BOOK[2..]].concat();
        let output = answered(&url, &args, Some("y\n")).await;
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("UID:7@doctolib\r\n"), "{text}");
        assert_eq!(*state.lock().unwrap(), (1, false, true));
        let people = ["-o", "text", "people"];
        let home = tempfile::tempdir().unwrap();
        let mut people = command(home.path(), &url, &people);
        people.env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
        assert_eq!(run(people).await.stdout, b"Erika (you)\n");
    };
    let yes = async {
        let (url, state) = practice(false, false).await;
        let output = answered(&url, &BOOK, Some("y\n")).await;
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.starts_with("Booked:\n\n  2099-01-20 09:00\n"),
            "{text}"
        );
        assert_eq!(*state.lock().unwrap(), (1, false, true));

        let cancel = ["-o", "text", "cancel", "2099-01-20 09:00"];
        let output = answered(&url, &cancel, Some("\n")).await;
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(*state.lock().unwrap(), (1, false, true));

        let home = tempfile::tempdir().unwrap();
        let mut cancel = command(home.path(), &url, &["-o", "text", "cancel", "7", "--yes"]);
        cancel.env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
        let output = run(cancel).await;
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with("Canceled: 2099-01-20 09:00"), "{text}");
        assert_eq!(*state.lock().unwrap(), (1, false, false));
    };
    let request = async {
        let (url, state) = practice(false, false).await;
        let args = ["-o", "text", "book", "/x/on-request", BOOK[4]];
        let output = answered(&url, &args, Some("y\n")).await;
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("Send this request"), "{text}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with("Requested (still to be"), "{text}");
        assert_eq!(*state.lock().unwrap(), (1, false, true));
    };
    // Exits even if the reservation can't be released.
    let stuck = async {
        let (url, state) = practice(true, false).await;
        let output = answered(&url, &BOOK, None).await;
        assert_eq!(output.status.code(), Some(1));
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("still be reserved"), "{text}");
        assert_eq!(*state.lock().unwrap(), (0, true, false));
    };
    // Also works before the prompt, while the slot is already reserved.
    let early = async {
        let (url, state) = practice(false, false).await;
        let home = tempfile::tempdir().unwrap();
        let mut book = command(home.path(), &url, &BOOK);
        book.env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
        let mut child = book.stderr(Stdio::null()).spawn().unwrap();
        while !state.lock().unwrap().1 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let id = child.id().to_string();
        Command::new("kill").args(["-INT", &id]).status().unwrap();
        let ended = tokio::task::spawn_blocking(move || child.wait().unwrap());
        assert_eq!(ended.await.unwrap().code(), Some(1));
        assert_eq!(*state.lock().unwrap(), (0, false, false));
    };
    tokio::join!(no, interrupted, calendar, yes, request, stuck, early);
}

#[tokio::test(flavor = "multi_thread")]
async fn warns_about_late_cancellations() {
    let soon = jiff::Timestamp::now() + Duration::from_hours(3);
    let own = json!({ "id": 7, "start_date": soon.to_string() });
    let session = [("set-cookie", "_doctolib_idp_access_token=x; Path=/")];
    let body = json!({ "data": { "confirmed": [own] } });
    let app = axum::Router::new().fallback(move || async move { (session, axum::Json(body)) });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let output = answered(&url, &["cancel", "7"], Some("n\n")).await;
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("less than 48 hours"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_for_a_required_address() {
    let book = async |input: &str, more: &[&str]| {
        let (url, state) = practice(false, true).await;
        let home = tempfile::tempdir().unwrap();
        let args = [&BOOK[..], more].concat();
        let mut command = command(home.path(), &url, &args);
        command.env("DOCTOLIB_SESSION", "eyJhbGci.x.sig");
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        drop(stdin);
        let output = tokio::task::spawn_blocking(move || child.wait_with_output().unwrap());
        let errors = String::from_utf8(output.await.unwrap().stderr).unwrap();
        let state = *state.lock().unwrap();
        (errors, state)
    };
    let address = "Musterweg 1, 12345 Musterstadt";
    let answer = format!("{address}\ny\n");
    let flag = ["--address", address];
    let (asked, given, none) =
        tokio::join!(book(&answer, &[]), book("y\n", &flag), book("\n", &[]),);
    for (errors, state) in [asked, given] {
        assert!(errors.contains(&format!("address: {address}")), "{errors}");
        assert_eq!(state, (1, false, true));
    }
    assert!(none.0.contains("error: nothing was booked"), "{}", none.0);
    assert_eq!(none.1, (0, false, false));
    let wrong = offline(&[&BOOK[..], &["--address", "Musterstadt"]].concat());
    assert_eq!(wrong.status.code(), Some(2));
}
