//! End-to-end tests for agent sign-in via CLI and MCP. A thread stands in for
//! the window process, so that no window opens.
#![cfg(unix)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, ElicitRequestParams, ElicitResult,
    ElicitationAction, Implementation,
};
use rmcp::service::RequestContext;
use rmcp::transport::TokioChildProcess;
use rmcp::{ClientHandler, ErrorData, RoleClient, ServiceExt as _};
use serde_json::{Value, json};

/// Home directory of a user who allows agents to sign in.
fn home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("doctolib");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "agent_login = true\n").unwrap();
    home
}

/// Replies like the window process: first with the first entry of `replies`,
/// then with the next one after each code. Returns the lines it receives.
fn window(home: &Path, replies: &'static [&'static str]) -> Arc<Mutex<Vec<String>>> {
    let listener = UnixListener::bind(home.join("doctolib/login.sock")).unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let got = Arc::clone(&lines);
    std::thread::spawn(move || {
        let mut codes = 0;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            codes += usize::from(!line.trim().is_empty());
            got.lock().unwrap().push(line.trim().to_owned());
            stream.write_all(replies[codes].as_bytes()).unwrap();
        }
    });
    lines
}

fn doctolib(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_doctolib"));
    for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("DOCTOLIB_")) {
        command.env_remove(name);
    }
    command
        .args(args)
        .env("XDG_STATE_HOME", home)
        .env("XDG_CONFIG_HOME", home)
        // Nothing is listening there.
        .env("DOCTOLIB_BASE_URL", "http://127.0.0.1:9")
        .env("DOCTOLIB_NO_KEYCHAIN", "1")
        .env("DOCTOLIB_LANG", "en")
        .env_remove("SSH_CONNECTION");
    command
}

fn error(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(1));
    serde_json::from_slice(&output.stderr).unwrap()
}

#[test]
fn accepts_the_code_in_a_second_command() {
    let home = home();
    let lines = window(home.path(), &["code_required", "code_refused", "signed_in"]);
    let run = |args: &[&str]| doctolib(home.path(), args).output().unwrap();
    let asked = error(&run(&["login", "--agent"]));
    assert_eq!(asked["status"], "code_required");
    let refused = error(&run(&["login", "--code", "111111"]));
    assert_eq!(refused["status"], "code_required");
    let text = refused["error"].as_str().unwrap();
    assert!(text.contains("was rejected"), "{text}");
    let wrong = error(&run(&["login", "--code", "x"]));
    assert_eq!(wrong["status"], "invalid_input");
    let done = run(&["login", "--code", "222 222"]);
    let done: Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(done, json!({ "signed_in": true }));
    assert_eq!(*lines.lock().unwrap(), ["", "111111", "222222"]);
}

#[test]
fn reports_why_it_cannot_sign_in() {
    let home = home();
    let run = |mut command: Command| error(&command.output().unwrap());
    let agent = ["login", "--agent"];

    let none = run(doctolib(home.path(), &["login", "--code", "111111"]));
    assert_eq!(none["status"], "sign_in_failed");
    // Depending on the system, there is no keychain or no window.
    let mut french = doctolib(home.path(), &["--country", "de", "login", "--agent"]);
    french.env("DOCTOLIB_COUNTRY", "fr");
    let failed = run(french);
    assert_eq!(failed["status"], "sign_in_failed");
    let text = failed["error"].as_str().unwrap();
    assert!(
        [
            "DOCTOLIB_NO_KEYCHAIN",
            "can't open a window",
            "Xvfb",
            "DOCTOLIB_SESSION_FILE"
        ]
        .iter()
        .any(|part| text.contains(part)),
        "{text}"
    );

    // The reason is only reported over the socket.
    let other = self::home();
    let window = doctolib(other.path(), &["login", "--window"]).output();
    let window = window.unwrap();
    assert!(window.status.success() && window.stdout.is_empty());

    let mut given = doctolib(home.path(), &agent);
    given.env("DOCTOLIB_SESSION", "x");
    assert_eq!(run(given)["status"], "invalid_input");

    let file = home.path().join("doctolib/config.toml");
    std::fs::write(&file, "agent_login = 1").unwrap();
    // Settings are loaded before the command runs.
    assert_eq!(run(doctolib(home.path(), &agent))["status"], "error");
    std::fs::write(&file, "").unwrap();
    for args in [&agent[..], &["login", "--window"]] {
        assert_eq!(run(doctolib(home.path(), args))["status"], "not_enabled");
    }
    let own = ["config", "set", "agent_login", "on"];
    assert_eq!(run(doctolib(home.path(), &own))["status"], "invalid_input");
}

#[test]
fn reports_a_window_that_fails() {
    for (replies, expected) in [
        (&["it is closed"][..], "it is closed"),
        (&[""], "isn't responding"),
    ] {
        let home = home();
        window(home.path(), replies);
        let output = doctolib(home.path(), &["login", "--agent"]).output();
        let failed = error(&output.unwrap());
        assert_eq!(failed["status"], "sign_in_failed");
        assert!(failed["error"].as_str().unwrap().contains(expected));
    }
}

/// A client whose user enters these codes and then declines.
#[derive(Clone)]
struct User {
    codes: Arc<Mutex<Vec<&'static str>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

#[expect(clippy::unused_async_trait_impl, reason = "required by the trait")]
impl ClientHandler for User {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::builder().enable_elicitation().build(),
            Implementation::new("test", "1.0.0"),
        )
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        let request = serde_json::to_value(request).unwrap();
        let message = request["message"].as_str().unwrap().to_owned();
        self.asked.lock().unwrap().push(message);
        Ok(match self.codes.lock().unwrap().pop() {
            Some(code) => {
                ElicitResult::new(ElicitationAction::Accept).with_content(json!({ "code": code }))
            }
            None => ElicitResult::new(ElicitationAction::Decline),
        })
    }
}

/// Calls the tool on a server with this home directory. Returns whether it
/// failed, and its JSON.
async fn call(home: &Path, client: impl ClientHandler, arguments: Value) -> (bool, Value) {
    let command = tokio::process::Command::from(doctolib(home, &["mcp"]));
    let client = client.serve(TokioChildProcess::new(command).unwrap()).await;
    let arguments = arguments.as_object().unwrap().clone();
    let params = CallToolRequestParams::new("doctolib_login").with_arguments(arguments);
    let result = client.unwrap().call_tool(params).await.unwrap();
    if result.is_error == Some(true) {
        let text = &result.content[0].as_text().unwrap().text;
        return (true, serde_json::from_str(text).unwrap());
    }
    (false, result.structured_content.unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn prompts_the_user_for_the_code() {
    let home = home();
    let lines = window(home.path(), &["code_required", "code_refused", "signed_in"]);
    let user = User {
        codes: Arc::new(Mutex::new(vec!["222222", "111111"])),
        asked: Arc::default(),
    };
    let (failed, result) = call(home.path(), user.clone(), json!({})).await;
    assert_eq!((failed, result), (false, json!({ "signed_in": true })));
    assert_eq!(*lines.lock().unwrap(), ["", "111111", "222222"]);
    let asked = user.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert!(asked[1].starts_with("That code was rejected."));
}

#[tokio::test(flavor = "multi_thread")]
async fn returns_code_required_to_the_model() {
    let user = User {
        codes: Arc::default(),
        asked: Arc::default(),
    };
    // The user declines.
    let declined = home();
    window(declined.path(), &["code_required"]);
    let (_, error) = call(declined.path(), user.clone(), json!({})).await;
    assert_eq!(error["status"], "sign_in_failed");

    // The model has the email, or the client can't show a form.
    let home = home();
    window(home.path(), &["code_required", "signed_in"]);
    let (_, error) = call(home.path(), user.clone(), json!({ "ask_user": false })).await;
    assert_eq!(error["status"], "code_required");
    let (_, error) = call(home.path(), (), json!({})).await;
    assert_eq!(error["status"], "code_required");
    let (failed, _) = call(home.path(), (), json!({ "code": "111111" })).await;
    assert!(!failed);
    assert_eq!(user.asked.lock().unwrap().len(), 1);
}
