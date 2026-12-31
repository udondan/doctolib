//! `doctolib book` and `doctolib cancel`. Both show what they're about to do
//! and ask for confirmation first.

use std::io::{self, Write as _};

use anyhow::Context as _;
use doctolib_core::model::{Address, OwnAppointment};
use doctolib_core::{Account, Client, Error, Order, Reservation, tr};
use serde::Serialize;

use crate::{terminal, text};

/// Output for a canceled appointment.
#[derive(Debug, Serialize)]
pub(crate) struct Canceled {
    pub(crate) canceled: OwnAppointment,
}

/// Asks a yes/no question. No answer or Ctrl-C counts as no.
async fn ask(question: &str, yes: bool) -> anyhow::Result<bool> {
    let choice = tr!(en: "[y/N]", de: "[j/N]", fr: "[o/N]", it: "[s/N]");
    let question = format!("{question} {choice}");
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
        let question = tr!(
            en: "This practice requires the patient's address, but there is none in your Doctolib account.\nAddress (e.g. Musterweg 1, 12345 Musterstadt):",
            de: "Diese Praxis verlangt die Adresse der Person, in Ihrem Doctolib-Konto ist aber keine hinterlegt.\nAdresse (z. B. Musterweg 1, 12345 Musterstadt):",
            fr: "Ce cabinet demande l'adresse du patient, mais votre compte Doctolib n'en contient pas.\nAdresse (p. ex. Musterweg 1, 12345 Musterstadt) :",
            it: "Questo studio richiede l'indirizzo del paziente, ma nel tuo account Doctolib non ce n'è uno.\nIndirizzo (ad es. Musterweg 1, 12345 Musterstadt):",
        );
        let answer = terminal::ask(&question).await?.unwrap_or_default();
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
    let question = if reservation.plan.on_request {
        tr!(
            en: "Send this request to the practice?",
            de: "Diese Anfrage an die Praxis senden?",
            fr: "Envoyer cette demande au cabinet ?",
            it: "Inviare questa richiesta allo studio?",
        )
    } else {
        tr!(
            en: "Book this appointment?",
            de: "Diesen Termin buchen?",
            fr: "Prendre ce rendez-vous ?",
            it: "Prenotare questo appuntamento?",
        )
    };
    if shown && ask(&question, yes).await.unwrap_or(false) {
        return Ok(Some(account.confirm(reservation).await?));
    }
    account.release().await?;
    let text = tr!(
        en: "Nothing was booked. The slot has been released.",
        de: "Es wurde nichts gebucht. Der Termin ist wieder frei.",
        fr: "Aucun rendez-vous n'a été pris. Le créneau a été libéré.",
        it: "Non è stato prenotato nulla. L'orario è di nuovo libero.",
    );
    eprintln!("\n{text}");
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
        let text = tr!(
            en: "This appointment is less than 48 hours away. The practice may charge a fee.",
            de: "Dieser Termin ist in weniger als 48 Stunden. Die Praxis kann eine Ausfallgebühr verlangen.",
            fr: "Ce rendez-vous a lieu dans moins de 48 heures. Le cabinet peut vous facturer des frais.",
            it: "Mancano meno di 48 ore a questo appuntamento. Lo studio potrebbe addebitarti un costo.",
        );
        eprintln!("  {text}");
    }
    let question = tr!(
        en: "Cancel this appointment?",
        de: "Diesen Termin absagen?",
        fr: "Annuler ce rendez-vous ?",
        it: "Disdire questo appuntamento?",
    );
    if !ask(&question, yes).await? {
        let text = tr!(
            en: "Nothing was canceled.",
            de: "Es wurde nichts abgesagt.",
            fr: "Aucun rendez-vous n'a été annulé.",
            it: "Non è stato disdetto nulla.",
        );
        eprintln!("\n{text}");
        return Ok(None);
    }
    let id = own.id.as_deref().context(tr!(
        en: "this appointment has no ID",
        de: "Dieser Termin hat keine ID",
        fr: "ce rendez-vous n'a pas d'identifiant",
        it: "questo appuntamento non ha un ID",
    ))?;
    account.cancel(id, reason, message).await?;
    own.canceled = true;
    Ok(Some(Canceled { canceled: own }))
}
