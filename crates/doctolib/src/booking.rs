//! `doctolib book` and `doctolib cancel`. Both show first what they would do,
//! and do it only after a yes.

use std::io::{self, Write as _};

use anyhow::Context as _;
use doctolib_core::model::{Address, OwnAppointment};
use doctolib_core::{Account, Client, Error, Order, Reservation};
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

/// Reads a line from stdin after a question. `None` after an interrupt.
async fn read(question: &str) -> anyhow::Result<Option<String>> {
    eprint!("\n{question} ");
    io::stderr().flush()?;
    // Not a task of the runtime, which would wait for it at the end.
    let (send, answer) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut answer = String::new();
        let _ = send.send(io::stdin().read_line(&mut answer).map(|_| answer));
    });
    tokio::select! {
        answer = answer => Ok(Some(answer??)),
        _ = tokio::signal::ctrl_c() => Ok(None),
    }
}

/// Asks. No answer and an interrupt count as no.
async fn ask(question: &str, yes: bool) -> anyhow::Result<bool> {
    let question = format!("{question} [y/N]");
    Ok(yes || read(&question).await?.is_some_and(|answer| is_yes(&answer)))
}

/// Reserves the appointment. `None` after an interrupt, which gives it back.
async fn reserve(
    account: &Account,
    client: &Client,
    order: &Order,
) -> anyhow::Result<Option<Reservation>> {
    tokio::select! {
        reservation = account.reserve(client, order) => Ok(Some(reservation?)),
        _ = tokio::signal::ctrl_c() => {
            account.release().await?;
            Ok(None)
        }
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
    let mut reserved = reserve(account, client, order).await;
    let missing =
        |error: &anyhow::Error| matches!(error.downcast_ref(), Some(Error::AddressMissing)) && !yes;
    if reserved.as_ref().is_err_and(missing) {
        let question = "The practice wants the address of the patient, and the account at \
                        Doctolib has none.\nAddress, like \"Musterweg 1, 12345 Musterstadt\":";
        let answer = read(question).await?.unwrap_or_default();
        if let Some(address) = Address::parse(&answer) {
            let order = Order {
                address: Some(address),
                ..order.clone()
            };
            reserved = reserve(account, client, &order).await;
        }
    }
    let Some(reservation) = reserved? else {
        return Ok(None);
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
    which: &str,
    reason: &str,
    message: &str,
    yes: bool,
) -> anyhow::Result<Option<Canceled>> {
    let mut own = account.appointment(which).await?;
    show(|out| text::own(&own, out))?;
    let start: jiff::Timestamp = own.start.parse().context("the time is not readable")?;
    if start.duration_since(jiff::Timestamp::now()).as_hours() < 48 {
        eprintln!("  It is in less than 48 hours, which the practice can charge for.");
    }
    if !ask("Cancel this appointment?", yes).await? {
        eprintln!("\nnothing is canceled");
        return Ok(None);
    }
    let id = own.id.as_deref().context("the appointment has no number")?;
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
