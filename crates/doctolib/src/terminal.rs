//! Answers of the user on stdin.

use std::io::{self, Write as _};
use std::sync::{Mutex, OnceLock, PoisonError};

use tokio::sync::mpsc::{Receiver, channel};

/// The lines of stdin, in order. One thread reads them, so that a question
/// that nobody waits for any more takes no line from the next one.
fn lines() -> &'static Mutex<Receiver<String>> {
    static LINES: OnceLock<Mutex<Receiver<String>>> = OnceLock::new();
    LINES.get_or_init(|| {
        // Endless input must not fill the memory.
        let (send, lines) = channel(16);
        // Not a task of the runtime, which would wait for it at the end.
        std::thread::spawn(move || {
            for line in io::stdin().lines().map_while(Result::ok) {
                let _ = send.blocking_send(line);
            }
        });
        Mutex::new(lines)
    })
}

/// The next line if there is one already.
#[cfg(target_os = "macos")]
pub(crate) fn line() -> Option<String> {
    let mut lines = lines().lock().unwrap_or_else(PoisonError::into_inner);
    lines.try_recv().ok()
}

/// Whether an answer is a clear yes.
pub(crate) fn is_yes(answer: &str) -> bool {
    let answer = answer.trim().to_lowercase();
    ["y", "yes", "j", "ja"].contains(&answer.as_str())
}

/// Like [`ask`], but the terminal does not show the answer.
#[cfg(target_os = "macos")]
pub(crate) async fn ask_hidden(question: &str) -> anyhow::Result<Option<String>> {
    let echo = |mode: &str| std::process::Command::new("/bin/stty").arg(mode).status();
    // Better no password than one that everybody can see.
    anyhow::ensure!(echo("-echo")?.success(), "cannot hide the password");
    let answer = ask(question).await;
    echo("echo")?;
    eprintln!();
    answer
}

/// Asks, and waits for a line. It is empty at the end of the input, and
/// `None` after an interrupt.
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
    fn needs_a_clear_yes() {
        for answer in ["y\n", " YES ", "j", "Ja\n"] {
            assert!(is_yes(answer), "{answer}");
        }
        for answer in ["", "\n", "n", "yeah", "yes no"] {
            assert!(!is_yes(answer), "{answer}");
        }
    }
}
