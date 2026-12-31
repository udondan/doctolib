//! Virtual screen for the sign-in window on servers and in containers.
//!
//! GTK reads the screen from the environment when it starts, so the process
//! that owns the screen starts `doctolib` once more to open the window.

use std::fs::{self, DirBuilder, File};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::Context as _;
use doctolib_core::{Country, Credentials, Lang};
use tokio::process::{Child, Command};
use tokio::signal::unix::{SignalKind, signal};

/// The X server. Part of the package `xvfb`.
const SERVER: &str = "Xvfb";
/// Tells the second process that nobody can see its window.
const ENV_HIDDEN: &str = "DOCTOLIB_HIDDEN_WINDOW";

fn set(env: &impl Fn(&str) -> Option<String>, name: &str) -> bool {
    env(name).is_some_and(|value| !value.is_empty())
}

/// Whether there is no screen, so that a virtual one is needed.
pub(super) fn needed(env: &impl Fn(&str) -> Option<String>) -> bool {
    !set(env, "DISPLAY") && !set(env, "WAYLAND_DISPLAY")
}

/// Whether the window is on a virtual screen, where nobody can see it.
pub(super) fn hidden(env: &impl Fn(&str) -> Option<String>) -> bool {
    set(env, ENV_HIDDEN)
}

/// Whether a virtual screen can be created.
pub(super) fn available(env: &impl Fn(&str) -> Option<String>) -> bool {
    let path = env("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| dir.join(SERVER).is_file())
}

/// Private directory for the screen's key and the browser's files. Deleted
/// when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: u128) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("doctolib-{name:x}"));
        // Fails if it exists, so nobody else can have prepared it.
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Entry for an X authority file that allows access with this key on any
/// display: family, address, display, method and key, each with its length.
fn authority(key: &[u8; 16]) -> Vec<u8> {
    const ANY: [u8; 2] = [0xff, 0xff];
    const METHOD: &[u8] = b"MIT-MAGIC-COOKIE-1";
    let mut entry = ANY.to_vec();
    entry.extend([0, 0, 0, 0]);
    entry.extend([0, u8::try_from(METHOD.len()).unwrap_or_default()]);
    entry.extend(METHOD);
    entry.extend([0, 16]);
    entry.extend(key);
    entry
}

/// A running X server. Stops when dropped.
struct Screen {
    server: std::process::Child,
    display: String,
}

impl Screen {
    /// Starts a server on the first free display. It only accepts local
    /// connections with the key in `authority`, and stops by itself if this
    /// process is killed, once the window is gone.
    fn start(authority: &Path) -> anyhow::Result<Self> {
        let mut server = std::process::Command::new(SERVER)
            .args(["-displayfd", "1", "-screen", "0", "1280x1000x24"])
            .args(["-nolisten", "tcp", "-terminate", "10", "-auth"])
            .arg(authority)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut number = String::new();
        // The server reports its number once it's ready.
        let read = server.stdout.take().map(BufReader::new);
        let read = read.map(|mut out| out.read_line(&mut number));
        let screen = Self {
            server,
            display: format!(":{}", number.trim()),
        };
        read.transpose()?;
        anyhow::ensure!(!number.trim().is_empty(), "{SERVER} quit unexpectedly");
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// Starts the process that opens the window on the screen.
fn open(
    country: Country,
    screen: &Screen,
    scratch: &Path,
    with: Option<&Credentials>,
) -> anyhow::Result<Child> {
    let window = Command::new(std::env::current_exe()?)
        .args(["--country", country.code(), "login", "--window"])
        .env("DISPLAY", &screen.display)
        .env("XAUTHORITY", scratch.join("key"))
        .env(ENV_HIDDEN, "1")
        .env("GDK_BACKEND", "x11")
        // Accessibility needs a message bus, which servers don't have.
        .env("NO_AT_BRIDGE", "1")
        .env("XDG_CACHE_HOME", scratch)
        .env("XDG_DATA_HOME", scratch)
        .env("DOCTOLIB_LANG", Lang::current().code())
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut window = window?;
    // Not in the arguments or the environment, which others may see.
    let stdin = window
        .stdin
        .take()
        .and_then(|stdin| stdin.into_owned_fd().ok());
    if let (Some(stdin), Some(with)) = (stdin, with) {
        write!(File::from(stdin), "{}\n{}", with.email, with.password())?;
    }
    Ok(window)
}

/// Opens the window on a virtual screen and waits until it's done. Stops both
/// if this process is asked to quit.
pub(super) async fn run(country: Country, with: Option<&Credentials>) -> anyhow::Result<()> {
    let mut random = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let (key_bytes, name) = random.split_at(16);
    let name = u128::from_ne_bytes(name.try_into()?);
    let scratch = Scratch::new(name)?;
    let key = scratch.0.join("key");
    let key_file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&key);
    key_file?.write_all(&authority(key_bytes.try_into()?))?;
    let (mut end, mut interrupt) = (
        signal(SignalKind::terminate())?,
        signal(SignalKind::interrupt())?,
    );
    let screen = Screen::start(&key).with_context(|| format!("can't start {SERVER}"))?;
    let mut window = open(country, &screen, &scratch.0, with)?;
    tokio::select! {
        done = window.wait() => anyhow::ensure!(done?.success(), "the window quit unexpectedly"),
        _ = end.recv() => window.kill().await?,
        _ = interrupt.recv() => window.kill().await?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_screen() {
        for name in ["DISPLAY", "WAYLAND_DISPLAY"] {
            assert!(!needed(&|asked| (asked == name).then(|| ":0".to_owned())));
        }
        assert!(needed(&|_| Some(String::new())));
        assert!(!hidden(&|_| None));
        assert!(!available(&|_| Some("/nowhere:/dev".to_owned())));
    }

    #[test]
    fn writes_an_authority_entry() {
        let entry = authority(&[7; 16]);
        assert_eq!(entry.len(), 2 + 2 + 2 + 2 + 18 + 2 + 16);
        assert_eq!(entry[..8], [255, 255, 0, 0, 0, 0, 0, 18]);
        assert_eq!(entry[26..], [&[0, 16][..], &[7; 16]].concat());
    }
}
