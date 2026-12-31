//! End-to-end test for signing in with the window on Windows. A local server
//! stands in for Doctolib's sign-in pages.
#![cfg(windows)]

#[path = "support/sign_in.rs"]
mod sign_in;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs `doctolib login` in a console and types these answers. Returns whether
/// it succeeded and everything the console showed.
fn in_console(home: &Path, url: &str, input: &[(&str, &str)]) -> (bool, String) {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    use std::io::{Read as _, Write as _};

    let size = PtySize {
        cols: 300,
        rows: 50,
        ..PtySize::default()
    };
    let console = native_pty_system().openpty(size).unwrap();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_doctolib"));
    command.args(["-o", "text", "--lang", "en", "login"]);
    command.env("DOCTOLIB_BASE_URL", url);
    command.env("DOCTOLIB_CONFIG", home.join("config.toml"));
    let mut child = console.slave.spawn_command(command).unwrap();
    drop(console.slave);
    let mut output = console.master.try_clone_reader().unwrap();
    let mut keys = console.master.take_writer().unwrap();
    let (send, bytes) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buffer = [0; 1000];
        while let Ok(count) = output.read(&mut buffer) {
            if count == 0 || send.send(buffer[..count].to_vec()).is_err() {
                break;
            }
        }
    });

    let (mut shown, mut seen) = (Vec::new(), 0);
    let mut input = input.iter().peekable();
    let start = Instant::now();
    let status = loop {
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "stuck: {}",
            String::from_utf8_lossy(&shown)
        );
        let new = bytes.recv_timeout(Duration::from_millis(200));
        if let Ok(new) = &new {
            // The console asks where the cursor is and waits for the answer.
            if new.windows(4).any(|part| part == b"\x1b[6n") {
                keys.write_all(b"\x1b[1;1R").unwrap();
            }
            shown.extend(new);
        }
        let text = String::from_utf8_lossy(&shown[seen..]).into_owned();
        if let Some((_, answer)) = input.next_if(|(prompt, _)| text.contains(prompt)) {
            seen = shown.len();
            // Type like a person, after the prompt.
            std::thread::sleep(Duration::from_millis(500));
            write!(keys, "{answer}\r").unwrap();
        }
        if new.is_err()
            && let Some(status) = child.try_wait().unwrap()
        {
            break status;
        }
    };
    (
        status.success(),
        String::from_utf8_lossy(&shown).into_owned(),
    )
}

#[test]
#[ignore = "uses the user's own files and Credential Manager, so it only runs in CI"]
fn asks_in_the_console_without_showing_the_password() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "").unwrap();
    let (url, _) = sign_in::serve();
    let answers = [
        ("sign in manually):", "a@example.org"),
        ("Password:", "made up"),
        ("just emailed you:", "123456"),
        ("[y/N]", "y"),
    ];
    let (done, text) = in_console(home.path(), &url, &answers);
    assert!(done && text.contains("Signed in."), "{text}");
    // It does show other input, so this isn't just a console without echo.
    assert!(text.contains("a@example.org"), "{text}");
    assert!(!text.contains("made up"), "{text}");

    // The credentials are saved now.
    let (done, text) = in_console(home.path(), &url, &[("just emailed you:", "123456")]);
    assert!(done && !text.contains("Password:"), "{text}");
    assert!(doctolib(home.path(), &url, &["logout", "--all"]).0);
}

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
