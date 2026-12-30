//! What the window for agents tells them, over a socket.
//!
//! Each connection sends one line, which is empty or a code, and gets one
//! reply, once the window knows more.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::agent::{CODE_REFUSED, CODE_REQUIRED};

/// How long a reply can take.
const REPLY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    /// The reply. `None` while the window works.
    reply: Option<String>,
    /// Whether it waits for a code.
    waits: bool,
    code: Option<String>,
}

pub(super) struct Exchange {
    state: Mutex<State>,
    changed: Condvar,
    socket: PathBuf,
}

impl Exchange {
    /// Listens on the socket. `None` if another window does already.
    pub(super) fn listen(socket: &Path) -> std::io::Result<Option<Arc<Self>>> {
        if UnixStream::connect(socket).is_ok() {
            return Ok(None);
        }
        let _ = fs::remove_file(socket);
        if let Some(dir) = socket.parent() {
            fs::create_dir_all(dir)?;
        }
        let listener = UnixListener::bind(socket)?;
        fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;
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
        let _ = stream.write_all(self.reply(line.trim()).as_bytes());
    }

    /// Takes a code, if there is one, and waits for what comes of it.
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
        let late = "the sign-in takes too long: try again in a minute";
        state.reply.clone().unwrap_or_else(|| late.to_owned())
    }

    /// Asks for a code, `again` if the last one was refused.
    pub(super) fn ask(&self, again: bool) {
        let reply = if again { CODE_REFUSED } else { CODE_REQUIRED };
        self.say(reply, true);
    }

    pub(super) fn code(&self) -> Option<String> {
        self.state().code.take()
    }

    /// The reply from now on.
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

    /// The window has closed, and what comes of it is not known yet.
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
        let mut stream = UnixStream::connect(socket).unwrap();
        writeln!(stream, "{line}").unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    }

    #[test]
    fn passes_a_code_on_and_waits_for_the_result() {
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
            window.tell("signed_in");
            [first, second]
        });
        assert_eq!(send(&socket, ""), CODE_REQUIRED);
        assert_eq!(send(&socket, "111111"), CODE_REFUSED);
        assert_eq!(send(&socket, ""), CODE_REFUSED);
        assert_eq!(send(&socket, "222222"), "signed_in");
        assert_eq!(send(&socket, "333333"), "signed_in");
        assert_eq!(window.join().unwrap(), ["111111", "222222"]);
        assert_eq!(exchange.code(), None);
        exchange.end();
        assert!(!socket.exists());
    }
}
