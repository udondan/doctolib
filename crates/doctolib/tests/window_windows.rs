//! End-to-end test for signing in with the window on Windows. A local server
//! stands in for Doctolib's sign-in pages.
#![cfg(windows)]

#[path = "support/sign_in.rs"]
mod sign_in;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs `doctolib` and returns whether it succeeded, and its messages.
fn doctolib(home: &Path, url: &str, args: &[&str]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_doctolib"));
    command
        .args(["-o", "json", "--lang", "en"])
        .args(args)
        .env("DOCTOLIB_BASE_URL", url)
        .env("DOCTOLIB_CONFIG", home.join("config.toml"))
        .env("DOCTOLIB_EMAIL_FILE", home.join("email"))
        .env("DOCTOLIB_PASSWORD_FILE", home.join("password"))
        .env("DOCTOLIB_LOG", "debug")
        .env("DOCTOLIB_LOG_FILE", home.join("log"))
        .env("TEMP", home.join("temp"))
        .env("TMP", home.join("temp"))
        .stdin(Stdio::null());
    let output = command.output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8(text).unwrap())
}

#[test]
#[ignore = "uses the user's own files and Credential Manager, so it only runs in CI"]
fn signs_in_with_the_window() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    std::fs::create_dir(home.join("temp")).unwrap();
    std::fs::write(home.join("config.toml"), "agent_login = true\n").unwrap();
    std::fs::write(home.join("email"), "a@example.org\n").unwrap();
    std::fs::write(home.join("password"), "made up\n").unwrap();
    let (url, state) = sign_in::serve();
    let run = |args: &[&str], expected: bool| {
        let (done, text) = doctolib(home, &url, args);
        let log = std::fs::read_to_string(home.join("log")).unwrap_or_default();
        assert_eq!(done, expected, "{args:?}: {text}\n{log}");
        text
    };

    let asked = run(&["login", "--agent"], false);
    assert!(asked.contains("code_required"), "{asked}");
    let refused = run(&["login", "--code", "999999"], false);
    assert!(refused.contains("was rejected"), "{refused}");
    run(&["login", "--code", "123456"], true);
    run(&["appointments"], true);

    // The window stays available for half a minute, then removes its files.
    let start = Instant::now();
    while std::fs::read_dir(home.join("temp"))
        .unwrap()
        .next()
        .is_some()
    {
        assert!(start.elapsed() < Duration::from_secs(90), "files left");
        std::thread::sleep(Duration::from_millis(500));
    }

    // Doctolib recognizes the device, so it doesn't need another code.
    std::thread::sleep(Duration::from_secs(35));
    state.lock().unwrap().valid += 1;
    run(&["appointments"], true);
    let starts = |state: &sign_in::State| {
        let all = state.requests.iter();
        all.filter(|path| *path == "/authn/start").count()
    };
    assert_eq!(starts(&state.lock().unwrap()), 2);
    run(&["logout", "--all"], true);
}
