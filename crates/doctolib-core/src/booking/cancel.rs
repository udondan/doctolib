//! Cancels the user's appointments.

use reqwest::Method;
use serde_json::json;

use super::{LOOKS, choose_time, coming, unless_unsent};
use crate::http::Reply;
use crate::model::OwnAppointment;
use crate::{Account, Country, Error, tr};

/// The cancellation reasons Doctolib offers.
pub const CANCEL_REASONS: [&str; 5] = [
    "other",
    "cannot_attend",
    "not_available",
    "not_needed",
    "found_another",
];

/// Maximum length of a message to the practice.
const MAX_MESSAGE: usize = 160;

/// Doctolib's explanation for refusing, if it gives one.
fn refusal(reply: &Reply) -> String {
    let body = &reply.body;
    let first = &body["errors"][0];
    let texts = [
        &first["error_message"],
        &first["error_code"],
        first,
        &body["error"],
    ];
    let text = texts.into_iter().find_map(|text| text.as_str());
    let status = reply.status;
    text.map_or_else(|| status.to_string(), |text| format!("{text} ({status})"))
}

impl Account {
    /// Finds the upcoming appointment with this ID or start time, e.g.
    /// `2027-01-31 09:00`.
    pub async fn appointment(&self, which: &str) -> Result<OwnAppointment, Error> {
        let _session = self.ready().await?;
        let is = |own: &OwnAppointment| {
            let start = std::slice::from_ref(&own.start);
            own.id.as_deref() == Some(which.trim()) || choose_time(start, which).is_some()
        };
        let mut found = coming(self.list().await?).filter(is);
        match (found.next(), found.next()) {
            (Some(own), None) => Ok(own),
            (None, _) => Err(Error::NotFound(tr!(
                en: "you have no upcoming appointment {which:?}, see `doctolib appointments`",
                de: "kein bevorstehender Termin {which:?}, siehe `doctolib appointments`",
                fr: "aucun rendez-vous à venir {which:?}, voir `doctolib appointments`",
                it: "nessun prossimo appuntamento {which:?}, vedi `doctolib appointments`",
            ))),
            (Some(_), Some(_)) => Err(Error::InvalidInput(tr!(
                en: "you have several appointments at that time: use the ID from `doctolib -o json appointments`",
                de: "Sie haben zu dieser Zeit mehrere Termine. Verwenden Sie die ID aus `doctolib -o json appointments`",
                fr: "vous avez plusieurs rendez-vous à cette heure-là : utilisez l'identifiant affiché par `doctolib -o json appointments`",
                it: "hai più appuntamenti a quell'ora: usa l'ID mostrato da `doctolib -o json appointments`",
            ))),
        }
    }

    /// Cancels an appointment returned by [`Self::appointment`]. `reason` must
    /// be one of [`CANCEL_REASONS`]. The practice sees `message`.
    pub async fn cancel(&self, id: &str, reason: &str, message: &str) -> Result<(), Error> {
        if self.country != Country::Germany {
            let message = tr!(
                en: "appointments can only be canceled in Germany: please use the website",
                de: "Termine lassen sich nur in Deutschland absagen. Bitte verwenden Sie die Website",
                fr: "les rendez-vous ne peuvent être annulés qu'en Allemagne : veuillez utiliser le site",
                it: "è possibile disdire appuntamenti solo in Germania: usa il sito",
            );
            return Err(Error::InvalidInput(message));
        }
        let plain = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_=".contains(c));
        if !plain || !CANCEL_REASONS.contains(&reason) {
            let all = CANCEL_REASONS.join(", ");
            let message = tr!(
                en: "the reason must be one of {all}",
                de: "Als Grund möglich sind: {all}",
                fr: "le motif doit être l'une de ces valeurs : {all}",
                it: "il motivo deve essere uno di questi: {all}",
            );
            return Err(Error::InvalidInput(message));
        }
        if message.chars().count() > MAX_MESSAGE {
            let message = tr!(
                en: "the message can't be longer than {MAX_MESSAGE} characters",
                de: "Die Nachricht darf höchstens {MAX_MESSAGE} Zeichen lang sein",
                fr: "le message ne peut pas dépasser {MAX_MESSAGE} caractères",
                it: "il messaggio non può superare i {MAX_MESSAGE} caratteri",
            );
            return Err(Error::InvalidInput(message));
        }
        let mut session = self.ready().await?;
        let path = format!("/account/appointments/{id}");
        let mut body = json!({ "reason": reason });
        if !message.is_empty() {
            body["message"] = message.into();
        }
        let sent = self.exchange(&mut session, Method::DELETE, &path, &[], Some(&body));
        let reply = unless_unsent(sent.await)?;
        let done = reply.as_ref().is_some_and(|reply| reply.success);
        // The list of appointments shows whether it worked, possibly after a
        // moment. If the list is incomplete, we also need a successful
        // response.
        for look in 0..LOOKS {
            if look > 0 {
                tokio::time::sleep(self.pause).await;
            }
            let list = self.list().await.map_err(|_| Error::OutcomeUnknown)?;
            let more = list.has_more;
            if coming(list).all(|own| own.id.as_deref() != Some(id)) {
                return if more && !done {
                    Err(Error::OutcomeUnknown)
                } else {
                    Ok(())
                };
            }
        }
        match reply {
            Some(reply) if !done => Err(Error::NotCanceled(refusal(&reply))),
            _ => Err(Error::OutcomeUnknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;
    use serde_json::Value;

    use super::*;

    #[test]
    fn reports_why_doctolib_refused() {
        let refused = |body: Value| {
            refusal(&Reply {
                success: false,
                status: StatusCode::BAD_REQUEST,
                missing: false,
                token: None,
                body,
            })
        };
        assert_eq!(refused(Value::Null), "400 Bad Request");
        for body in [
            json!({ "error": "too late" }),
            json!({ "errors": ["too late"] }),
            json!({ "errors": [{ "error_code": "too late" }] }),
        ] {
            assert_eq!(refused(body), "too late (400 Bad Request)");
        }
    }
}
