//! End-to-end tests for signing in with the window on a virtual screen, as on
//! a server. A local server stands in for Doctolib's sign-in pages.
#![cfg(all(target_os = "linux", feature = "window"))]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{AppendHeaders, Html, IntoResponse, Redirect, Response};
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use rmcp::{Peer, RoleClient, ServiceExt as _};
use serde_json::{Value, json};

const REALM: &str = "/authn/patient/realms/doctolib-patient/";

/// What the server knows.
#[derive(Default)]
struct State {
    /// Every request.
    requests: Vec<String>,
    /// Number of the only valid sign-in. Every renewal replaces it.
    valid: u32,
    /// Whether to refuse the email, like a bot protection.
    refuses: bool,
    /// Whether to ask for something that only the user can do.
    puzzles: bool,
}

type Shared = Arc<Mutex<State>>;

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
        "/auth/patient_de" => Redirect::to(&format!("{REALM}renew")).into_response(),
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

/// A server that runs until the test ends, and a user's home directory with
/// their credentials in files.
struct Setup {
    home: tempfile::TempDir,
    base_url: String,
    state: Shared,
}

impl Setup {
    fn new() -> Self {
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
                let app = axum::Router::new()
                    .fallback(move |request| respond(Arc::clone(&shared), request));
                axum::serve(listener, app).await
            })
        });
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("doctolib");
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(home.path().join("tmp")).unwrap();
        std::fs::write(dir.join("config.toml"), "agent_login = true\n").unwrap();
        std::fs::write(home.path().join("email"), "a@example.org\n").unwrap();
        std::fs::write(home.path().join("password"), "made up\n").unwrap();
        Self {
            home,
            base_url: format!("http://{}", address.recv().unwrap()),
            state,
        }
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("DOCTOLIB_")) {
            command.env_remove(name);
        }
        let home = self.home.path();
        command
            .env("XDG_STATE_HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env("TMPDIR", home.join("tmp"))
            .env("DOCTOLIB_BASE_URL", &self.base_url)
            .env("DOCTOLIB_LANG", "en")
            .env("DOCTOLIB_SESSION_FILE", home.join("secret/session.json"))
            .env("DOCTOLIB_EMAIL_FILE", home.join("email"))
            .env("DOCTOLIB_PASSWORD_FILE", home.join("password"))
            // Never open the developer's keychain or a real window.
            .env("DOCTOLIB_NO_KEYCHAIN", "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null());
        command
    }

    fn doctolib(&self, args: &[&str]) -> Command {
        let mut command = self.command(env!("CARGO_BIN_EXE_doctolib"));
        command.args(["-o", "json"]).args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.doctolib(args).output().unwrap()
    }

    /// Runs a command that must fail, and returns its status and message.
    fn error(&self, args: &[&str]) -> (String, String) {
        let output = self.run(args);
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        let text = |name: &str| error[name].as_str().unwrap().to_owned();
        (text("status"), text("error"))
    }

    /// Runs a command that must succeed.
    fn succeeds(&self, args: &[&str]) {
        let output = self.run(args);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {errors}");
    }

    fn requests(&self, path: &str) -> usize {
        let state = self.state.lock().unwrap();
        state.requests.iter().filter(|one| *one == path).count()
    }

    /// Ends the session, as Doctolib does after a while.
    fn expire(&self) {
        self.state.lock().unwrap().valid += 1;
    }

    /// Waits until the window process and its screen are gone.
    fn wait_for_window(&self) {
        let start = Instant::now();
        let tmp = self.home.path().join("tmp");
        while self.home.path().join("doctolib/login.sock").exists()
            || std::fs::read_dir(&tmp).unwrap().next().is_some()
        {
            assert!(start.elapsed() < Duration::from_secs(60), "still running");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn status(result: &(String, String)) -> &str {
    &result.0
}

#[test]
fn signs_in_on_a_server_and_stays_signed_in() {
    let setup = Setup::new();
    // Nobody has signed in yet, so the command does that by itself.
    let asked = setup.error(&["appointments"]);
    assert_eq!(status(&asked), "code_required", "{asked:?}");
    let refused = setup.error(&["login", "--code", "999999"]);
    assert_eq!(status(&refused), "code_required", "{refused:?}");
    assert!(refused.1.contains("was rejected"));
    setup.succeeds(&["login", "--code", "123 456"]);
    // The window started only once.
    assert_eq!(setup.requests("/authn/start"), 1);

    let file = setup.home.path().join("secret/session.json");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("device=known"), "{text}");
    assert!(!text.contains("made up") && !text.contains("example.org"));

    // Each command renews the session. Doing that at the same time must not
    // lose the new cookie.
    let both = [(); 3].map(|()| {
        setup
            .doctolib(&["appointments"])
            .stdout(Stdio::null())
            .spawn()
    });
    for one in both {
        assert!(one.unwrap().wait().unwrap().success());
    }
    assert_eq!(setup.requests("/authn/start"), 1);
    setup.wait_for_window();

    // Doctolib recognizes the device, so it doesn't need another code.
    setup.expire();
    setup.succeeds(&["appointments"]);
    assert_eq!(setup.requests("/authn/end"), 2);
    setup.wait_for_window();

    // Agents need permission.
    let config = setup.home.path().join("doctolib/config.toml");
    std::fs::write(config, "").unwrap();
    setup.expire();
    assert_eq!(status(&setup.error(&["appointments"])), "login_required");
}

#[test]
fn stops_when_doctolib_refuses_the_window() {
    let setup = Setup::new();
    setup.state.lock().unwrap().refuses = true;
    let first = setup.error(&["login", "--agent"]);
    assert_eq!(status(&first), "blocked", "{first:?}");
    let count = setup.state.lock().unwrap().requests.len();
    // Nothing is sent for an hour, not even if the user asks for it.
    for args in [
        &["login", "--agent"][..],
        &["appointments"],
        &["lookup", "x"],
    ] {
        let again = setup.error(args);
        assert_eq!(status(&again), "blocked", "{again:?}");
    }
    setup.wait_for_window();
    assert_eq!(setup.state.lock().unwrap().requests.len(), count);
}

#[test]
fn does_not_repeat_a_rejected_password() {
    let setup = Setup::new();
    let password = setup.home.path().join("password");
    std::fs::write(&password, "wrong").unwrap();
    let (kind, text) = setup.error(&["login", "--agent"]);
    assert_eq!(kind, "sign_in_failed");
    assert!(text.contains("DOCTOLIB_PASSWORD_FILE"), "{text}");
    setup.wait_for_window();
    let count = setup.requests("/authn/code");
    for args in [&["login", "--agent"][..], &["appointments"]] {
        let (kind, text) = setup.error(args);
        assert_eq!(kind, "sign_in_failed");
        assert!(
            text.contains("rejected the email or password last time"),
            "{text}"
        );
    }
    assert_eq!(setup.requests("/authn/code"), count);

    // It does once the user has corrected it.
    std::fs::write(&password, "made up").unwrap();
    let asked = setup.error(&["login", "--agent"]);
    assert_eq!(status(&asked), "code_required", "{asked:?}");
    setup.succeeds(&["login", "--code", "123456"]);
    assert!(!setup.home.path().join("doctolib/login.json").exists());
    setup.wait_for_window();
}

/// Runs `doctolib` in a terminal with this input.
fn in_terminal(setup: &Setup, args: &str, input: &[(&str, &str)]) -> (bool, String) {
    in_terminal_with(setup, args, input, |command| {
        command.env_remove("DOCTOLIB_EMAIL_FILE");
    })
}

/// The same in a different environment.
fn in_terminal_with(
    setup: &Setup,
    args: &str,
    input: &[(&str, &str)],
    change: impl FnOnce(&mut Command),
) -> (bool, String) {
    use std::io::{Read as _, Write as _};

    let program = env!("CARGO_BIN_EXE_doctolib");
    let mut command = setup.command("script");
    change(&mut command);
    let mut child = command
        .args(["-qec", &format!("{program} {args}"), "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut stdin, mut stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let mut text = String::new();
    let mut byte = [0];
    let mut input = input.iter();
    let mut next = input.next();
    // Read bytes, because prompts don't end with a line break.
    while stdout.read(&mut byte).unwrap() == 1 {
        text.push(byte[0].into());
        if let Some((_, answer)) = next.filter(|(prompt, _)| text.ends_with(prompt)) {
            writeln!(stdin, "{answer}").unwrap();
            next = input.next();
        }
    }
    (child.wait().unwrap().success(), text)
}

#[test]
fn asks_in_the_terminal() {
    let setup = Setup::new();
    let answers = [
        ("Doctolib email: ", "a@example.org"),
        ("Password: ", "made up"),
        ("just emailed you: ", "999999"),
        ("just emailed you: ", "123456"),
    ];
    let (done, text) = in_terminal(&setup, "-o text login", &answers);
    assert!(done && text.contains("Signed in."), "{text}");
    assert!(text.contains("That code was rejected."), "{text}");
    assert!(!text.contains("made up"), "{text}");
    setup.wait_for_window();

    // An expired session doesn't stop a command in a terminal either.
    setup.expire();
    let (done, text) = in_terminal(&setup, "-o text appointments", &answers[..2]);
    assert!(done && text.contains("session has expired"), "{text}");
    setup.wait_for_window();

    let wrong = [answers[0], ("Password: ", "wrong")];
    let (done, text) = in_terminal(&setup, "-o text login", &wrong);
    assert!(!done, "{text}");
    assert!(
        text.contains("Doctolib rejected the email or password"),
        "{text}"
    );
    // Without a code, there's nothing left to do.
    std::fs::remove_file(setup.home.path().join("secret/session.json")).unwrap();
    setup.wait_for_window();
    let none = [answers[0], answers[1], ("just emailed you: ", "")];
    let (done, text) = in_terminal(&setup, "-o text login", &none);
    assert!(!done && text.contains("interrupted"), "{text}");
    end_window(&setup);
    let empty = [answers[0], ("Password: ", "")];
    let (done, text) = in_terminal(&setup, "-o text login", &empty);
    assert!(!done && text.contains("the password is empty"), "{text}");
}

#[test]
fn uses_the_files_in_the_terminal() {
    let setup = Setup::new();
    let code = [("just emailed you: ", "123456")];
    let (done, text) = in_terminal_with(&setup, "-o text login", &code, |_| {});
    assert!(done && text.contains("Signed in."), "{text}");
    assert!(!text.contains("Doctolib email"), "{text}");
    setup.wait_for_window();
}

/// Asks the window process to quit, as when a container stops.
fn end_window(setup: &Setup) {
    signal_window(setup, "-TERM");
    let start = Instant::now();
    let tmp = setup.home.path().join("tmp");
    while std::fs::read_dir(&tmp).unwrap().next().is_some() {
        assert!(start.elapsed() < Duration::from_secs(10), "still running");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn signal_window(setup: &Setup, signal: &str) {
    let marker = format!("XDG_STATE_HOME={}", setup.home.path().display());
    let ours = |entry: &std::fs::DirEntry| {
        let read = |name| std::fs::read_to_string(entry.path().join(name)).unwrap_or_default();
        let environment = read("environ");
        read("cmdline").contains("--window")
            && environment.contains(&marker)
            && !environment.contains("DOCTOLIB_HIDDEN_WINDOW")
    };
    let processes = std::fs::read_dir("/proc").unwrap().flatten().filter(ours);
    let ids: Vec<_> = processes.map(|entry| entry.file_name()).collect();
    assert_eq!(ids.len(), 1);
    let mut kill = Command::new("kill");
    assert!(kill.arg(signal).args(&ids).status().unwrap().success());
}

/// Calls a tool and returns its result, or its error with `status`.
async fn call(client: &Peer<RoleClient>, tool: &'static str, arguments: Value) -> Value {
    let arguments = arguments.as_object().unwrap().clone();
    let params = CallToolRequestParams::new(tool).with_arguments(arguments);
    let result = client.call_tool(params).await.unwrap();
    result.structured_content.unwrap_or_else(|| {
        let text = &result.content[0].as_text().unwrap().text;
        serde_json::from_str(text).unwrap()
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn signs_in_again_for_agents() {
    let setup = Setup::new();
    let allowed = "agent_login = true\nagent_booking = true\nagent_documents = true\n";
    std::fs::write(setup.home.path().join("doctolib/config.toml"), allowed).unwrap();
    let command = tokio::process::Command::from(setup.doctolib(&["mcp"]));
    let server = TokioChildProcess::new(command).unwrap();
    let client = ().serve(server).await.unwrap();
    // It starts signing in by itself, but needs a code.
    let asked = call(&client, "doctolib_appointments", json!({})).await;
    assert_eq!(asked["status"], "code_required");
    let done = call(&client, "doctolib_login", json!({ "code": "123456" })).await;
    assert_eq!(done, json!({ "signed_in": true }));

    let cancel = json!({ "appointment": "7", "preview": true });
    for (tool, arguments, field) in [
        ("doctolib_appointments", json!({}), "confirmed"),
        ("doctolib_people", json!({}), "people"),
        ("doctolib_documents", json!({}), "documents"),
        ("doctolib_cancel", cancel, "status"),
    ] {
        setup.wait_for_window();
        setup.expire();
        let found = call(&client, tool, arguments).await;
        assert!(found.get(field).is_some(), "{tool}: {found}");
        assert_ne!(found["status"], "login_required", "{tool}");
    }
    assert_eq!(setup.requests("/authn/start"), 5);
    client.cancel().await.unwrap();
    setup.wait_for_window();
}

/// A screen as on a desktop.
struct Screen {
    server: std::process::Child,
    display: String,
}

impl Screen {
    fn new() -> Self {
        use std::io::{BufRead as _, BufReader};

        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut number = String::new();
        let mut output = BufReader::new(server.stdout.take().unwrap());
        output.read_line(&mut number).unwrap();
        Self {
            server,
            display: format!(":{}", number.trim()),
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.server.kill().unwrap();
        self.server.wait().unwrap();
    }
}

#[test]
fn uses_a_screen_if_there_is_one() {
    let setup = Setup::new();
    let screen = Screen::new();
    let run = |args: &[&str]| {
        let mut command = setup.doctolib(args);
        command.env("DISPLAY", &screen.display).output().unwrap()
    };
    let asked = run(&["login", "--agent"]);
    let text = String::from_utf8_lossy(&asked.stderr);
    assert!(text.contains("code_required"), "{text}");
    // A second window closes right away.
    assert!(run(&["login", "--window"]).status.success());
    assert_eq!(setup.requests("/authn/start"), 1);
    assert!(run(&["login", "--code", "123456"]).status.success());
    // It didn't need a virtual screen.
    let tmp = std::fs::read_dir(setup.home.path().join("tmp")).unwrap();
    assert!(
        tmp.flatten()
            .all(|entry| !entry.path().join("key").exists())
    );
    setup.wait_for_window();
}

#[test]
fn shows_the_window_if_the_user_is_needed() {
    let setup = Setup::new();
    let screen = Screen::new();
    setup.state.lock().unwrap().puzzles = true;
    let mut command = setup.doctolib(&["login", "--agent"]);
    let log = setup.home.path().join("log");
    command
        .env("DOCTOLIB_LOG", "debug")
        .env("DOCTOLIB_LOG_FILE", &log)
        .env("DISPLAY", &screen.display);
    let output = command.output().unwrap();
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("in the window that just opened"), "{text}");
    signal_window(&setup, "-INT");
    setup.wait_for_window();

    let log = std::fs::read_to_string(log).unwrap();
    for expected in [
        "/authn/start\"",
        "status=200",
        "asked for page=\"other\"",
        "token=false identity=false",
        "Are you sure?",
    ] {
        assert!(log.contains(expected), "{expected}: {log}");
    }
    assert!(!log.contains("made up"), "{log}");
}

#[test]
fn opens_the_window_from_a_terminal() {
    let setup = Setup::new();
    let screen = Screen::new();
    let doctolib = |args: &str, input: &[(&str, &str)]| {
        in_terminal_with(&setup, args, input, |command| {
            command
                .env("DISPLAY", &screen.display)
                .env_remove("DOCTOLIB_EMAIL_FILE");
        })
    };
    let email = "sign in manually): ";
    let answers = [
        (email, "a@example.org"),
        ("Password: ", "made up"),
        // An empty line isn't a code.
        ("just emailed you: ", ""),
        ("just emailed you: ", "999999"),
        ("just emailed you: ", "123456"),
    ];
    let (done, text) = doctolib("-o text login", &answers);
    assert!(done && text.contains("Signed in."), "{text}");
    assert!(text.contains("That code was rejected."), "{text}");

    setup.expire();
    let (done, text) = doctolib("-o text appointments", &answers[..2]);
    assert!(done && text.contains("session has expired"), "{text}");

    // It doesn't ask for credentials it already has.
    let (done, text) = in_terminal_with(&setup, "-o text login", &[], |command| {
        command.env("DISPLAY", &screen.display);
    });
    assert!(done && text.contains("Signed in."), "{text}");

    // The user can also fill in the page. Here, they press Ctrl-C.
    let (done, text) = doctolib("-o text login", &[(email, ""), ("automatically.", "\x03")]);
    assert!(!done && text.contains("interrupted"), "{text}");
}

#[test]
fn reports_a_window_that_does_not_open() {
    let setup = Setup::new();
    let screen = Screen::new();
    let mut command = setup.doctolib(&["login", "--agent"]);
    // The socket can't be created there.
    let state = setup.home.path().join("email");
    command
        .env("DISPLAY", &screen.display)
        .env("XDG_STATE_HOME", state);
    let output = command.output().unwrap();
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"],
        "sign-in failed: can't open the sign-in window"
    );
}

#[test]
fn explains_what_is_missing() {
    let setup = Setup::new();
    let run = |change: &dyn Fn(&mut Command)| {
        let mut command = setup.doctolib(&["login", "--agent"]);
        change(&mut command);
        let output = command.output().unwrap();
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["status"], "sign_in_failed");
        error["error"].as_str().unwrap().to_owned()
    };
    let nowhere = run(&|command| {
        command.env_remove("DOCTOLIB_SESSION_FILE");
    });
    assert!(nowhere.contains("set DOCTOLIB_SESSION_FILE"), "{nowhere}");
    let server = run(&|command| {
        command.env("PATH", "/nowhere");
    });
    assert!(server.contains("Xvfb isn't installed"), "{server}");
    let nobody = run(&|command| {
        command.env_remove("DOCTOLIB_EMAIL_FILE");
    });
    assert!(nobody.contains("no saved email and password"), "{nobody}");
    setup.wait_for_window();
    // A server that can't start.
    let bin = setup.home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("Xvfb"), "#!/bin/sh\n").unwrap();
    let all = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(bin.join("Xvfb"), all).unwrap();
    let broken = run(&|command| {
        command.env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    });
    assert!(broken.contains("can't start Xvfb"), "{broken}");
    assert_eq!(setup.state.lock().unwrap().requests.len(), 0);
}
