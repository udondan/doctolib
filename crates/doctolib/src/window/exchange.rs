//! Lets the sign-in window report to agents over a socket.
//!
//! Each connection sends one line, either empty or containing a code, and
//! receives one line in reply as soon as there's something to report.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

use crate::agent::{CODE_REFUSED, CODE_REQUIRED, WORKING};

/// Maximum time until a reply.
const REPLY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    /// The current reply, or `None` while the sign-in is in progress.
    reply: Option<String>,
    /// Whether the sign-in is waiting for a code.
    waits: bool,
    code: Option<String>,
}

pub(super) struct Exchange {
    state: Mutex<State>,
    changed: Condvar,
    socket: PathBuf,
}

impl Exchange {
    /// Starts listening. Returns `None` if another window already does.
    pub(super) fn listen(socket: &Path) -> std::io::Result<Option<Arc<Self>>> {
        fs::create_dir_all(socket.parent().unwrap_or(Path::new("")))?;
        // Two windows may open at the same time. Only one may continue.
        let lock = fs::File::create(socket.with_extension("lock"))?;
        lock.lock()?;
        if UnixStream::connect(socket).is_ok() {
            return Ok(None);
        }
        let _ = fs::remove_file(socket);
        let listener = UnixListener::bind(socket)?;
        // On Windows, the directory belongs to the user.
        #[cfg(unix)]
        fs::set_permissions(socket, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        let exchange = Arc::new(Self {
            state: Mutex::default(),
            changed: Condvar::new(),
            socket: socket.to_owned(),
        });
        let serving = Arc::clone(&exchange);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let exchange = Arc::clone(&serving);
                thread::spawn(move || exchange.serve(&stream));
            }
        });
        Ok(Some(exchange))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self, mut stream: &UnixStream) {
        let mut line = String::new();
        let _ = stream.set_read_timeout(Some(REPLY));
        if BufReader::new(stream.take(64))
            .read_line(&mut line)
            .is_err()
        {
            return;
        }
        // The line break ends the reply, because on Windows, clients don't always
        // notice when the connection is closed.
        let reply = self.reply(line.trim()).replace('\n', " ") + "\n";
        let _ = stream.write_all(reply.as_bytes());
    }

    /// Accepts a code, if there is one, and waits for the outcome.
    fn reply(&self, code: &str) -> String {
        let mut state = self.state();
        if state.waits && !code.is_empty() {
            *state = State {
                code: Some(code.to_owned()),
                ..State::default()
            };
        }
        let working = |state: &mut State| state.reply.is_none();
        let waited = self.changed.wait_timeout_while(state, REPLY, working);
        let (state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        state.reply.clone().unwrap_or(WORKING.to_owned())
    }

    /// Requests a code. `again` means the last one was rejected.
    pub(super) fn ask(&self, again: bool) {
        let reply = if again { CODE_REFUSED } else { CODE_REQUIRED };
        self.say(reply, true);
    }

    pub(super) fn code(&self) -> Option<String> {
        self.state().code.take()
    }

    /// Sets the reply from now on.
    pub(super) fn tell(&self, reply: &str) {
        self.say(reply, false);
    }

    fn say(&self, reply: &str, waits: bool) {
        *self.state() = State {
            reply: Some(reply.to_owned()),
            waits,
            code: None,
        };
        self.changed.notify_all();
    }

    /// The window has closed, but the outcome isn't known yet.
    pub(super) fn work(&self) {
        *self.state() = State::default();
    }

    /// Stops listening.
    pub(super) fn end(&self) {
        let _ = fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(socket: &Path, line: &str) -> String {
        crate::agent::talk(socket, line).unwrap()
    }

    #[test]
    fn forwards_a_code_and_waits_for_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("login.sock");
        let exchange = Exchange::listen(&socket).unwrap().unwrap();
        assert!(Exchange::listen(&socket).unwrap().is_none());
        let window = Arc::clone(&exchange);
        let window = thread::spawn(move || {
            let code = || {
                loop {
                    if let Some(code) = window.code() {
                        return code;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            };
            window.ask(false);
            let first = code();
            window.ask(true);
            let second = code();
            window.tell("signed\nin");
            [first, second]
        });
        assert_eq!(send(&socket, ""), CODE_REQUIRED);
        assert_eq!(send(&socket, "111111"), CODE_REFUSED);
        assert_eq!(send(&socket, ""), CODE_REFUSED);
        // Replies are always a single line.
        assert_eq!(send(&socket, "222222"), "signed in");
        assert_eq!(send(&socket, "333333"), "signed in");
        assert_eq!(window.join().unwrap(), ["111111", "222222"]);
        assert_eq!(exchange.code(), None);

        // Anything that isn't text is ignored.
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(b"\xff\n").unwrap();
        let timeout = Some(Duration::from_secs(5));
        stream.set_read_timeout(timeout).unwrap();
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        assert_eq!(reply, "");
        exchange.end();
        assert!(!socket.exists());
    }
}
