//! Prompts and user input on stdin.

use std::io::{self, Write as _};
use std::sync::{Mutex, OnceLock, PoisonError};

use doctolib_core::tr;
use tokio::sync::mpsc::{Receiver, channel};

/// Lines from stdin in order. A single thread reads them, so that an abandoned
/// prompt can't swallow input meant for the next one.
fn lines() -> &'static Mutex<Receiver<String>> {
    static LINES: OnceLock<Mutex<Receiver<String>>> = OnceLock::new();
    LINES.get_or_init(|| {
        // Bounded, so that endless input can't use up all memory.
        let (send, lines) = channel(16);
        // Use a plain thread: the runtime would wait for a blocking task on
        // shutdown.
        std::thread::spawn(move || {
            #[cfg(windows)]
            reads::start();
            for line in io::stdin().lines().map_while(Result::ok) {
                #[cfg(windows)]
                reads::end();
                let _ = send.blocking_send(line);
                #[cfg(windows)]
                reads::start();
            }
        });
        Mutex::new(lines)
    })
}

/// Keeps the thread from reading ahead on Windows. Microsoft doesn't document
/// whether hiding the input also applies to a read that has already started. If
/// it didn't, a password would be visible.
#[cfg(windows)]
mod reads {
    use std::sync::{Condvar, Mutex, PoisonError};

    #[derive(PartialEq)]
    enum State {
        Idle,
        Wanted,
        Reading,
    }

    static STATE: Mutex<State> = Mutex::new(State::Idle);
    static CHANGED: Condvar = Condvar::new();

    /// Waits until someone wants a line.
    pub(super) fn start() {
        let state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let state = CHANGED.wait_while(state, |state| *state != State::Wanted);
        *state.unwrap_or_else(PoisonError::into_inner) = State::Reading;
    }

    pub(super) fn end() {
        *STATE.lock().unwrap_or_else(PoisonError::into_inner) = State::Idle;
    }

    /// Makes the thread read a line, unless it's already reading one.
    pub(super) fn want() {
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        if *state == State::Idle {
            *state = State::Wanted;
            CHANGED.notify_all();
        }
    }
}

/// Returns the next line if one is already available.
#[cfg(sign_in_window)]
pub(crate) fn line() -> Option<String> {
    #[cfg(windows)]
    reads::want();
    let mut lines = lines().lock().unwrap_or_else(PoisonError::into_inner);
    lines.try_recv().ok()
}

/// Whether an answer clearly means yes.
pub(crate) fn is_yes(answer: &str) -> bool {
    let answer = answer.trim().to_lowercase();
    let yes = ["y", "yes", "j", "ja", "o", "oui", "s", "si", "sì"];
    yes.contains(&answer.as_str())
}

/// Shows or hides what the user types. Returns whether that worked.
#[cfg(unix)]
fn echo(on: bool) -> io::Result<bool> {
    let mode = if on { "echo" } else { "-echo" };
    let status = std::process::Command::new("/bin/stty").arg(mode).status();
    Ok(status?.success())
}

#[cfg(windows)]
fn echo(on: bool) -> io::Result<bool> {
    use winapi_util::{HandleRef, console};

    /// `ENABLE_ECHO_INPUT`
    const ECHO: u32 = 0x4;
    let mode = console::mode(HandleRef::stdin())? & !ECHO;
    console::set_mode(HandleRef::stdin(), mode | if on { ECHO } else { 0 })?;
    Ok(true)
}

fn visible() -> String {
    tr!(
        en: "can't hide the password input",
        de: "Die Passworteingabe lässt sich nicht verbergen",
        fr: "impossible de masquer la saisie du mot de passe",
        it: "impossibile nascondere l'immissione della password",
    )
}

/// Like [`ask`], but without echoing the input.
pub(crate) async fn ask_hidden(question: &str) -> anyhow::Result<Option<String>> {
    // Don't ask for a password if it would be visible.
    anyhow::ensure!(echo(false)?, visible());
    let answer = ask(question).await;
    echo(true)?;
    eprintln!();
    answer
}

/// Prints a prompt and waits for a line. Returns an empty string at the end of
/// input and `None` if interrupted.
pub(crate) async fn ask(question: &str) -> anyhow::Result<Option<String>> {
    eprint!("\n{question} ");
    io::stderr().flush()?;
    #[cfg(windows)]
    reads::want();
    tokio::select! {
        line = std::future::poll_fn(|context| {
            let mut lines = lines().lock().unwrap_or_else(PoisonError::into_inner);
            lines.poll_recv(context)
        }) => Ok(Some(line.unwrap_or_default())),
        _ = tokio::signal::ctrl_c() => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_why_it_does_not_ask() {
        assert_eq!(visible(), "can't hide the password input");
    }

    #[test]
    fn requires_a_clear_yes() {
        for answer in ["y\n", " YES ", "j", "Ja\n", "o", "Oui", "s", "Sì"] {
            assert!(is_yes(answer), "{answer}");
        }
        for answer in ["", "\n", "n", "yeah", "yes no"] {
            assert!(!is_yes(answer), "{answer}");
        }
    }
}
