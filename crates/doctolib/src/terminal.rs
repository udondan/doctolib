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
            for line in io::stdin().lines().map_while(Result::ok) {
                let _ = send.blocking_send(line);
            }
        });
        Mutex::new(lines)
    })
}

/// Returns the next line if one is already available.
#[cfg(window)]
pub(crate) fn line() -> Option<String> {
    let mut lines = lines().lock().unwrap_or_else(PoisonError::into_inner);
    lines.try_recv().ok()
}

/// Whether an answer clearly means yes.
pub(crate) fn is_yes(answer: &str) -> bool {
    let answer = answer.trim().to_lowercase();
    let yes = ["y", "yes", "j", "ja", "o", "oui", "s", "si", "sì"];
    yes.contains(&answer.as_str())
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
    let echo = |mode: &str| std::process::Command::new("/bin/stty").arg(mode).status();
    // Don't ask for a password if it would be visible.
    let hidden = echo("-echo")?.success();
    anyhow::ensure!(hidden, visible());
    let answer = ask(question).await;
    echo("echo")?;
    eprintln!();
    answer
}

/// Prints a prompt and waits for a line. Returns an empty string at the end of
/// input and `None` if interrupted.
pub(crate) async fn ask(question: &str) -> anyhow::Result<Option<String>> {
    eprint!("\n{question} ");
    io::stderr().flush()?;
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
