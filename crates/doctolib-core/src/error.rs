//! Errors, each with a stable [`Error::status`] for scripts and agents.

use std::path::PathBuf;
use std::{fmt, io};

use jiff::Timestamp;

use crate::lang::moment;
use crate::model::ErrorBody;
use crate::tr;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Invalid input, detected before sending anything.
    InvalidInput(String),
    /// The user isn't signed in, or their session has expired.
    LoginRequired,
    /// The system keychain returned an error.
    Keychain(#[from] keyring_core::Error),
    /// A file with the user's session or credentials can't be used.
    SecretFile {
        path: PathBuf,
        reason: String,
    },
    /// Doctolib emailed the user a code that is needed to continue.
    CodeRequired {
        refused: bool,
    },
    /// An unattended sign-in failed.
    SignInFailed(String),
    /// The user hasn't given agents permission.
    NotEnabled(String),
    /// More than one appointment type matches.
    AmbiguousType {
        candidates: Vec<String>,
    },
    /// No appointment type matches.
    UnknownType {
        candidates: Vec<String>,
    },
    /// The slot isn't available or is already taken.
    SlotTaken {
        candidates: Vec<String>,
    },
    /// The booking has to be completed on the website. Nothing was booked.
    NeedsWebsite {
        reason: String,
        url: String,
    },
    /// The practice requires the patient's address, which the account doesn't
    /// have.
    AddressMissing,
    /// Doctolib may still be holding a reserved slot. It expires by itself.
    NotReleased {
        reason: String,
    },
    NotCanceled(String),
    /// The response to a booking or cancellation was lost.
    OutcomeUnknown,
    /// The service refused a request, just now or recently, so nothing is sent
    /// for a while.
    Blocked {
        service: &'static str,
        until: Timestamp,
    },
    /// Our own rate limit has been reached, so nothing is sent.
    LimitReached {
        service: &'static str,
        max: usize,
        period: &'static str,
        until: Timestamp,
    },
    /// Request timestamps can't be saved, so nothing is sent.
    State(io::Error),
    /// Something doesn't exist, e.g. a location or a profile.
    NotFound(String),
    /// The profile exists but no longer offers online booking.
    Gone(String),
    /// The service can't be reached or returned an error.
    Unavailable {
        service: &'static str,
        reason: String,
    },
    Timeout(&'static str),
    /// The response wasn't in the expected format. Doctolib may have changed
    /// something.
    UnexpectedAnswer {
        path: String,
        reason: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl Error {
    /// The message in the current language.
    #[expect(clippy::too_many_lines, reason = "each message has four lines")]
    fn message(&self) -> String {
        match self {
            Self::InvalidInput(text) | Self::NotEnabled(text) => text.clone(),
            Self::LoginRequired => tr!(
                en: "you're not signed in or your session has expired: run `doctolib login`, or update DOCTOLIB_SESSION if you use it",
                de: "Sie sind nicht angemeldet oder Ihre Sitzung ist abgelaufen. Führen Sie `doctolib login` aus oder aktualisieren Sie DOCTOLIB_SESSION, falls Sie es verwenden",
                fr: "vous n'êtes pas connecté ou votre session a expiré : lancez `doctolib login`, ou mettez à jour DOCTOLIB_SESSION si vous l'utilisez",
                it: "non hai effettuato l'accesso o la sessione è scaduta: esegui `doctolib login`, oppure aggiorna DOCTOLIB_SESSION se la usi",
            ),
            Self::Keychain(error) => tr!(
                en: "can't access the keychain: {error}",
                de: "Kein Zugriff auf den Schlüsselbund: {error}",
                fr: "impossible d'accéder au trousseau : {error}",
                it: "impossibile accedere al portachiavi: {error}",
            ),
            Self::SecretFile { path, reason } => {
                let path = path.display();
                tr!(
                    en: "can't use {path}: {reason}",
                    de: "{path} lässt sich nicht verwenden: {reason}",
                    fr: "impossible d'utiliser {path} : {reason}",
                    it: "impossibile usare {path}: {reason}",
                )
            }
            Self::CodeRequired { refused: true } => tr!(
                en: "that code was rejected. Doctolib emailed the user a code: pass it to the doctolib_login tool or to `doctolib login --code <code>`",
                de: "Dieser Code wurde abgelehnt. Doctolib hat einen Code per E-Mail geschickt. Übergeben Sie ihn mit `doctolib login --code <Code>`",
                fr: "ce code a été refusé. Doctolib a envoyé un code par e-mail : saisissez-le avec `doctolib login --code <code>`",
                it: "questo codice è stato rifiutato. Doctolib ha inviato un codice via email: inseriscilo con `doctolib login --code <codice>`",
            ),
            Self::CodeRequired { refused: false } => tr!(
                en: "Doctolib emailed the user a code: pass it to the doctolib_login tool or to `doctolib login --code <code>`",
                de: "Doctolib hat einen Code per E-Mail geschickt. Übergeben Sie ihn mit `doctolib login --code <Code>`",
                fr: "Doctolib a envoyé un code par e-mail : saisissez-le avec `doctolib login --code <code>`",
                it: "Doctolib ha inviato un codice via email: inseriscilo con `doctolib login --code <codice>`",
            ),
            Self::SignInFailed(reason) => tr!(
                en: "sign-in failed: {reason}",
                de: "Anmeldung fehlgeschlagen: {reason}",
                fr: "échec de la connexion : {reason}",
                it: "accesso non riuscito: {reason}",
            ),
            Self::AmbiguousType { .. } => tr!(
                en: "more than one appointment type matches",
                de: "Mehrere Terminarten passen",
                fr: "plusieurs motifs de consultation correspondent",
                it: "più prestazioni corrispondono alla ricerca",
            ),
            Self::UnknownType { .. } => tr!(
                en: "no matching appointment type is available online",
                de: "Keine passende Terminart ist online buchbar",
                fr: "aucun motif de consultation correspondant n'est disponible en ligne",
                it: "nessuna prestazione corrispondente è prenotabile online",
            ),
            Self::SlotTaken { .. } => tr!(
                en: "that slot isn't available",
                de: "Dieser Termin ist nicht verfügbar",
                fr: "ce créneau n'est pas disponible",
                it: "questo orario non è disponibile",
            ),
            Self::NeedsWebsite { reason, url } => tr!(
                en: "nothing was booked: {reason}. Please book on the website: {url}",
                de: "Es wurde nichts gebucht: {reason}. Bitte buchen Sie auf der Website: {url}",
                fr: "aucun rendez-vous n'a été pris : {reason}. Veuillez prendre rendez-vous sur le site : {url}",
                it: "non è stato prenotato nulla: {reason}. Prenota sul sito: {url}",
            ),
            Self::AddressMissing => tr!(
                en: "nothing was booked: the practice requires the patient's address, but there is none in your Doctolib account",
                de: "Es wurde nichts gebucht: Die Praxis verlangt die Adresse der Person, in Ihrem Doctolib-Konto ist aber keine hinterlegt",
                fr: "aucun rendez-vous n'a été pris : le cabinet demande l'adresse du patient, mais votre compte Doctolib n'en contient pas",
                it: "non è stato prenotato nulla: lo studio richiede l'indirizzo del paziente, ma nel tuo account Doctolib non ce n'è uno",
            ),
            Self::NotReleased { reason } => tr!(
                en: "{reason}. The slot may still be reserved: please discard it on Doctolib's website",
                de: "{reason}. Der Termin ist möglicherweise noch reserviert. Bitte verwerfen Sie ihn auf der Doctolib-Website",
                fr: "{reason}. Le créneau est peut-être encore réservé : veuillez l'abandonner sur le site de Doctolib",
                it: "{reason}. L'orario potrebbe essere ancora riservato: annullalo sul sito di Doctolib",
            ),
            Self::NotCanceled(reason) => tr!(
                en: "Doctolib didn't cancel the appointment: {reason}",
                de: "Doctolib hat den Termin nicht abgesagt: {reason}",
                fr: "Doctolib n'a pas annulé le rendez-vous : {reason}",
                it: "Doctolib non ha disdetto l'appuntamento: {reason}",
            ),
            Self::OutcomeUnknown => tr!(
                en: "Doctolib didn't confirm whether this worked: check your appointments before you try again",
                de: "Doctolib hat nicht bestätigt, ob das geklappt hat. Prüfen Sie Ihre Termine, bevor Sie es erneut versuchen",
                fr: "Doctolib n'a pas confirmé l'opération : vérifiez vos rendez-vous avant de réessayer",
                it: "Doctolib non ha confermato l'operazione: controlla i tuoi appuntamenti prima di riprovare",
            ),
            Self::Blocked { service, until } => {
                let until = moment(*until);
                tr!(
                    en: "{service} is refusing requests: try again after {until}",
                    de: "{service} lehnt Anfragen ab. Versuchen Sie es nach {until} erneut",
                    fr: "{service} refuse les requêtes : réessayez après le {until}",
                    it: "{service} rifiuta le richieste: riprova dopo il {until}",
                )
            }
            Self::LimitReached {
                service,
                max,
                period,
                until,
            } => {
                let until = moment(*until);
                let per = match *period {
                    "day" => tr!(en: "per day", de: "pro Tag", fr: "par jour", it: "al giorno"),
                    _ => tr!(en: "per hour", de: "pro Stunde", fr: "par heure", it: "all'ora"),
                };
                tr!(
                    en: "the limit of {max} requests {per} to {service} has been reached: try again after {until}",
                    de: "Das Limit von {max} Anfragen {per} an {service} ist erreicht. Versuchen Sie es nach {until} erneut",
                    fr: "la limite de {max} requêtes {per} vers {service} est atteinte : réessayez après le {until}",
                    it: "è stato raggiunto il limite di {max} richieste {per} a {service}: riprova dopo il {until}",
                )
            }
            Self::State(error) => tr!(
                en: "can't save the request history: {error}",
                de: "Der Anfrageverlauf lässt sich nicht speichern: {error}",
                fr: "impossible d'enregistrer l'historique des requêtes : {error}",
                it: "impossibile salvare la cronologia delle richieste: {error}",
            ),
            Self::NotFound(what) => tr!(
                en: "not found: {what}",
                de: "Nicht gefunden: {what}",
                fr: "introuvable : {what}",
                it: "non trovato: {what}",
            ),
            Self::Gone(what) => tr!(
                en: "no online booking: {what}",
                de: "Keine Online-Buchung: {what}",
                fr: "pas de prise de rendez-vous en ligne : {what}",
                it: "nessuna prenotazione online: {what}",
            ),
            Self::Unavailable { service, reason } => tr!(
                en: "{service} is unavailable: {reason}",
                de: "{service} ist nicht erreichbar: {reason}",
                fr: "{service} est indisponible : {reason}",
                it: "{service} non è disponibile: {reason}",
            ),
            Self::Timeout(service) => tr!(
                en: "{service} didn't respond in time",
                de: "{service} hat nicht rechtzeitig geantwortet",
                fr: "{service} n'a pas répondu à temps",
                it: "{service} non ha risposto in tempo",
            ),
            Self::UnexpectedAnswer { path, reason } => tr!(
                en: "unexpected response from {path}: {reason}",
                de: "Unerwartete Antwort von {path}: {reason}",
                fr: "réponse inattendue de {path} : {reason}",
                it: "risposta inattesa da {path}: {reason}",
            ),
        }
    }

    /// Stable identifier of the error, e.g. `blocked`.
    pub fn status(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "invalid_input",
            Self::LoginRequired => "login_required",
            Self::Keychain(_) | Self::SecretFile { .. } => "keychain_error",
            Self::CodeRequired { .. } => "code_required",
            Self::SignInFailed(_) => "sign_in_failed",
            Self::NotEnabled(_) => "not_enabled",
            Self::AmbiguousType { .. } => "ambiguous_type",
            Self::UnknownType { .. } => "unknown_type",
            Self::SlotTaken { .. } => "slot_taken",
            Self::NeedsWebsite { .. } => "needs_website",
            Self::AddressMissing => "address_missing",
            Self::NotReleased { .. } => "not_released",
            Self::NotCanceled(_) => "not_canceled",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::Blocked { .. } => "blocked",
            Self::LimitReached { .. } => "limit_reached",
            Self::State(_) => "state_error",
            Self::NotFound(_) => "not_found",
            Self::Gone(_) => "no_online_booking",
            Self::Unavailable { .. } => "unavailable",
            Self::Timeout(_) => "timeout",
            Self::UnexpectedAnswer { .. } => "unexpected_answer",
        }
    }

    /// The error in its output format.
    pub fn body(&self) -> ErrorBody {
        ErrorBody {
            error: self.to_string(),
            status: self.status().to_owned(),
            retry_after: match self {
                Self::Blocked { until, .. } | Self::LimitReached { until, .. } => Some(*until),
                _ => None,
            },
            candidates: match self {
                Self::AmbiguousType { candidates }
                | Self::UnknownType { candidates }
                | Self::SlotTaken { candidates } => candidates.clone(),
                _ => Vec::new(),
            },
        }
    }

    pub(crate) fn from_reqwest(service: &'static str, error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout(service)
        } else {
            // The URL contains search terms, which must not end up in
            // messages.
            Self::Unavailable {
                service,
                reason: chain(&error.without_url()),
            }
        }
    }
}

/// An error message including its causes.
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lang;

    #[test]
    fn describes_every_error_in_a_machine_readable_way() {
        let until: Timestamp = "2026-12-01T06:00:00Z".parse().unwrap();
        let service = "Doctolib";
        let limit = Error::LimitReached {
            service,
            max: 600,
            period: "hour",
            until,
        };
        let answer = Error::UnexpectedAnswer {
            path: "/x".into(),
            reason: "no JSON".into(),
        };
        for (error, status, message) in [
            (
                Error::LoginRequired,
                "login_required",
                "you're not signed in or your session has expired: run `doctolib login`, or update \
                 DOCTOLIB_SESSION if you use it",
            ),
            (
                Error::Keychain(keyring_core::Error::NoEntry),
                "keychain_error",
                "can't access the keychain: No matching credential found",
            ),
            (
                Error::CodeRequired { refused: true },
                "code_required",
                "that code was rejected. Doctolib emailed the user a code: pass it to the \
                 doctolib_login tool or to `doctolib login --code <code>`",
            ),
            (
                Error::SignInFailed("x".into()),
                "sign_in_failed",
                "sign-in failed: x",
            ),
            (Error::NotEnabled("x".into()), "not_enabled", "x"),
            (
                Error::InvalidInput("empty".into()),
                "invalid_input",
                "empty",
            ),
            (
                Error::Blocked { service, until },
                "blocked",
                "Doctolib is refusing requests: try again after 2026-12-01T06:00:00Z",
            ),
            (
                limit,
                "limit_reached",
                "the limit of 600 requests per hour to Doctolib has been reached: try again after \
                 2026-12-01T06:00:00Z",
            ),
            (
                Error::State(io::Error::other("full")),
                "state_error",
                "can't save the request history: full",
            ),
            (
                Error::NotCanceled("x".into()),
                "not_canceled",
                "Doctolib didn't cancel the appointment: x",
            ),
            (
                Error::OutcomeUnknown,
                "outcome_unknown",
                "Doctolib didn't confirm whether this worked: check your appointments before you try \
                 again",
            ),
            (Error::NotFound("/x".into()), "not_found", "not found: /x"),
            (
                Error::Gone("/x".into()),
                "no_online_booking",
                "no online booking: /x",
            ),
            (
                Error::Unavailable {
                    service,
                    reason: "500".into(),
                },
                "unavailable",
                "Doctolib is unavailable: 500",
            ),
            (
                Error::Timeout(service),
                "timeout",
                "Doctolib didn't respond in time",
            ),
            (
                answer,
                "unexpected_answer",
                "unexpected response from /x: no JSON",
            ),
        ] {
            let body = error.body();
            assert_eq!(body.status, status);
            assert_eq!(body.error, message);
            let waits = matches!(status, "blocked" | "limit_reached");
            assert_eq!(body.retry_after, waits.then_some(until), "{status}");
        }
    }

    #[test]
    fn explains_errors_in_all_languages() {
        let until: Timestamp = "2026-12-01T12:00:00Z".parse().unwrap();
        let limit = Error::LimitReached {
            service: "Doctolib",
            max: 600,
            period: "day",
            until,
        };
        for (lang, expired, start) in [
            (
                Lang::De,
                "Sie sind nicht angemeldet",
                "Das Limit von 600 Anfragen pro Tag an Doctolib ist erreicht. Versuchen Sie es nach ",
            ),
            (
                Lang::Fr,
                "vous n'êtes pas connecté",
                "la limite de 600 requêtes par jour vers Doctolib est atteinte : réessayez après le ",
            ),
            (
                Lang::It,
                "non hai effettuato l'accesso",
                "è stato raggiunto il limite di 600 richieste al giorno a Doctolib: riprova dopo il ",
            ),
        ] {
            let (first, second) = lang.within(|| (Error::LoginRequired.body(), limit.body()));
            assert!(first.error.starts_with(expired), "{}", first.error);
            assert_eq!(first.status, "login_required");
            assert!(second.error.starts_with(start), "{}", second.error);
            assert_eq!(second.retry_after, Some(until));
        }
    }
}
