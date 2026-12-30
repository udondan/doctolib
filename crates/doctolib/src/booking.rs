//! `doctolib book` and `doctolib cancel`. Both show first what they would do,
//! and do it only after a yes.

use std::io::{self, Write as _};

use anyhow::Context as _;
use doctolib_core::model::{Address, OwnAppointment};
use doctolib_core::{Account, Client, Error, Order, Reservation};
use serde::Serialize;

use crate::{terminal, text};

/// A canceled appointment, as output.
#[derive(Debug, Serialize)]
pub(crate) struct Canceled {
    pub(crate) canceled: OwnAppointment,
}

/// Asks. No answer and an interrupt count as no.
async fn ask(question: &str, yes: bool) -> anyhow::Result<bool> {
    let question = format!("{question} [y/N]");
    Ok(yes
        || terminal::ask(&question)
            .await?
            .is_some_and(|answer| terminal::is_yes(&answer)))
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
        let question = "This practice requires the patient's address, but your Doctolib account \
                        has none.\nAddress (e.g. Musterweg 1, 12345 Musterstadt):";
        let answer = terminal::ask(question).await?.unwrap_or_default();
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
    eprintln!("\nNothing was booked. The time slot has been released.");
    Ok(None)
}

/// Whether an appointment is so soon that the practice can charge for a
/// cancellation. An unreadable time counts as late.
pub(crate) fn late(own: &OwnAppointment) -> bool {
    let start = own.start.parse::<jiff::Timestamp>();
    start.map_or(true, |start| {
        start.duration_since(jiff::Timestamp::now()).as_hours() < 48
    })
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
    if late(&own) {
        eprintln!("  This appointment is in less than 48 hours. The practice may charge a fee.");
    }
    if !ask("Cancel this appointment?", yes).await? {
        eprintln!("\nNothing was canceled.");
        return Ok(None);
    }
    let id = own.id.as_deref().context("the appointment has no number")?;
    account.cancel(id, reason, message).await?;
    own.canceled = true;
    Ok(Some(Canceled { canceled: own }))
}
