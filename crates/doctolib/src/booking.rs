//! `doctolib book` and `doctolib cancel`. Both show what they're about to do
//! and ask for confirmation first.

use std::io::{self, Write as _};

use anyhow::Context as _;
use doctolib_core::model::{Address, OwnAppointment};
use doctolib_core::{Account, Client, Error, Order, Reservation};
use serde::Serialize;

use crate::{terminal, text};

/// Output for a canceled appointment.
#[derive(Debug, Serialize)]
pub(crate) struct Canceled {
    pub(crate) canceled: OwnAppointment,
}

/// Asks a yes/no question. No answer or Ctrl-C counts as no.
async fn ask(question: &str, yes: bool) -> anyhow::Result<bool> {
    let question = format!("{question} [y/N]");
    Ok(yes
        || terminal::ask(&question)
            .await?
            .is_some_and(|answer| terminal::is_yes(&answer)))
}

/// Reserves the slot. Returns `None` if interrupted, after releasing it again.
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

/// Prints something alongside a prompt, separate from the output.
fn show(print: impl FnOnce(&mut Vec<u8>) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let mut shown = Vec::new();
    print(&mut shown)?;
    Ok(io::stderr().write_all(&shown)?)
}

/// Reserves the slot, shows the details and books it if the user confirms.
/// Returns `None` if they decline.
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
        let question = "This practice requires the patient's address, but there is none in your \
                        Doctolib account.\nAddress (e.g. Musterweg 1, 12345 Musterstadt):";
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
    // Users can't agree to something they haven't seen, so treat a display
    // error as a no and release the slot.
    let shown = show(|out| text::plan(&reservation.plan, out)).is_ok();
    if shown && ask("Book this appointment?", yes).await.unwrap_or(false) {
        return Ok(Some(account.confirm(reservation).await?));
    }
    account.release().await?;
    eprintln!("\nNothing was booked. The slot has been released.");
    Ok(None)
}

/// Whether an appointment is so soon that the practice may charge a
/// cancellation fee. If the time can't be parsed, assume it is.
pub(crate) fn late(own: &OwnAppointment) -> bool {
    let start = own.start.parse::<jiff::Timestamp>();
    start.map_or(true, |start| {
        start.duration_since(jiff::Timestamp::now()).as_hours() < 48
    })
}

/// Shows the appointment and cancels it if the user confirms.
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
        eprintln!("  This appointment is less than 48 hours away. The practice may charge a fee.");
    }
    if !ask("Cancel this appointment?", yes).await? {
        eprintln!("\nNothing was canceled.");
        return Ok(None);
    }
    let id = own.id.as_deref().context("this appointment has no ID")?;
    account.cancel(id, reason, message).await?;
    own.canceled = true;
    Ok(Some(Canceled { canceled: own }))
}
