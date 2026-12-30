//! `doctolib book` and `doctolib cancel`. Both show first what they would do,
//! and do it only after a yes.

use std::io::{self, Write as _};

use anyhow::Context as _;
use doctolib_core::model::OwnAppointment;
use doctolib_core::{Account, Client, Order};
use serde::Serialize;

use crate::text;

/// A canceled appointment, as output.
#[derive(Debug, Serialize)]
pub(crate) struct Canceled {
    pub(crate) canceled: OwnAppointment,
}

fn is_yes(answer: &str) -> bool {
    let answer = answer.trim().to_lowercase();
    ["y", "yes", "j", "ja"].contains(&answer.as_str())
}

/// Asks, and reads the answer from stdin. No answer and an interrupt count as
/// no.
async fn ask(question: &str, yes: bool) -> anyhow::Result<bool> {
    if yes {
        return Ok(true);
    }
    eprint!("\n{question} [y/N] ");
    io::stderr().flush()?;
    // Not a task of the runtime, which would wait for it at the end.
    let (send, answer) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut answer = String::new();
        let _ = send.send(io::stdin().read_line(&mut answer).map(|_| answer));
    });
    tokio::select! {
        answer = answer => Ok(is_yes(&answer??)),
        _ = tokio::signal::ctrl_c() => Ok(false),
    }
}

/// Shows something next to the question, not in the output.
fn show(print: impl FnOnce(&mut Vec<u8>) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let mut shown = Vec::new();
    print(&mut shown)?;
    Ok(io::stderr().write_all(&shown)?)
}

/// Reserves the appointment, shows it, and books it after a yes. Returns
/// nothing if the user does not want it.
pub(crate) async fn book(
    account: &Account,
    client: &Client,
    order: &Order,
    yes: bool,
) -> anyhow::Result<Option<OwnAppointment>> {
    let reservation = tokio::select! {
        reservation = account.reserve(client, order) => reservation?,
        _ = tokio::signal::ctrl_c() => {
            account.release().await?;
            return Ok(None);
        }
    };
    // What the user cannot see, they cannot want. So a failure is a no, which
    // gives the appointment back.
    let shown = show(|out| text::plan(&reservation.plan, out)).is_ok();
    if shown && ask("Book this appointment?", yes).await.unwrap_or(false) {
        return Ok(Some(account.confirm(reservation).await?));
    }
    account.release().await?;
    eprintln!("\nnothing is booked, the reservation is given back");
    Ok(None)
}

/// Shows the appointment, and cancels it after a yes.
pub(crate) async fn cancel(
    account: &Account,
    id: &str,
    reason: &str,
    message: &str,
    yes: bool,
) -> anyhow::Result<Option<Canceled>> {
    let mut own = account.appointment(id).await?;
    show(|out| text::own(&own, out))?;
    let start: jiff::Timestamp = own.start.parse().context("the time is not readable")?;
    if start.duration_since(jiff::Timestamp::now()).as_hours() < 48 {
        eprintln!("  It is in less than 48 hours, which the practice can charge for.");
    }
    if !ask("Cancel this appointment?", yes).await? {
        eprintln!("\nnothing is canceled");
        return Ok(None);
    }
    account.cancel(id, reason, message).await?;
    own.canceled = true;
    Ok(Some(Canceled { canceled: own }))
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
