//! The errors, each with a stable [`Error::status`] for scripts and agents.

use std::io;

use jiff::Timestamp;

use crate::model::ErrorBody;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Input that cannot be used, found before any request.
    #[error("{0}")]
    InvalidInput(String),
    /// Nobody is signed in, or the sign-in has ended.
    #[error(
        "you are not signed in, or your session has expired: run `doctolib login`, or update DOCTOLIB_SESSION if you use it"
    )]
    LoginRequired,
    /// The keychain of the operating system failed.
    #[error("cannot access the keychain: {0}")]
    Keychain(#[from] keyring_core::Error),
    /// Doctolib sent a code by email, which has to be passed on.
    #[error(
        "{}Doctolib sent the user a code by email: pass it on with the tool doctolib_login or `doctolib login --code <code>`",
        if *.refused { "that code was not accepted. " } else { "" }
    )]
    CodeRequired { refused: bool },
    /// A sign-in without the user did not work.
    #[error("the sign-in failed: {0}")]
    SignInFailed(String),
    /// The user did not allow it to agents.
    #[error("{0}")]
    NotEnabled(String),
    /// Several kinds of appointments fit.
    #[error("several appointment types match")]
    AmbiguousReason { candidates: Vec<String> },
    /// No kind of appointment fits.
    #[error("no matching appointment type can be booked online")]
    UnknownReason { candidates: Vec<String> },
    /// The time cannot be booked, or not any more.
    #[error("that time is not available")]
    SlotTaken { candidates: Vec<String> },
    /// Only the website can finish the booking. Nothing is booked.
    #[error("nothing was booked: {reason}. Please book on the website: {url}")]
    NeedsWebsite { reason: String, url: String },
    /// The practice wants the address of the patient, and the account has none.
    #[error(
        "nothing was booked: the practice requires the patient's address, but your Doctolib account has none"
    )]
    AddressMissing,
    /// Doctolib still holds a reserved appointment, which ends by itself.
    #[error("{reason}. The time slot may still be reserved: please discard it on doctolib.de")]
    NotReleased { reason: String },
    #[error("Doctolib did not cancel the appointment: {0}")]
    NotCanceled(String),
    /// The answer to a booking or a cancellation got lost.
    #[error(
        "Doctolib did not confirm whether this worked: check your appointments before you try again"
    )]
    OutcomeUnknown,
    /// The service refused a request, now or earlier, so nothing is sent for
    /// a while.
    #[error("{service} is blocking requests: try again after {until}")]
    Blocked {
        service: &'static str,
        until: Timestamp,
    },
    /// The own limit of requests is used up, so nothing is sent.
    #[error("limit of {max} requests per {period} to {service} reached: try again after {until}")]
    LimitReached {
        service: &'static str,
        max: usize,
        period: &'static str,
        until: Timestamp,
    },
    /// The times of the requests cannot be stored, so nothing is sent.
    #[error("cannot save the request history: {0}")]
    State(io::Error),
    /// There is no such thing, like a place or a profile.
    #[error("not found: {0}")]
    NotFound(String),
    /// Doctolib has the thing, but offers no online booking for it any more.
    #[error("no online booking: {0}")]
    Gone(String),
    /// The service cannot be reached or answered with an error status.
    #[error("{service} is unavailable: {reason}")]
    Unavailable {
        service: &'static str,
        reason: String,
    },
    #[error("{0} did not respond in time")]
    Timeout(&'static str),
    /// An answer does not look as expected, maybe because Doctolib changed.
    #[error("unexpected response from {path}: {reason}")]
    UnexpectedAnswer { path: String, reason: String },
}

impl Error {
    /// A stable name of the kind of error, like `blocked`.
    pub fn status(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "invalid_input",
            Self::LoginRequired => "login_required",
            Self::Keychain(_) => "keychain_error",
            Self::CodeRequired { .. } => "code_required",
            Self::SignInFailed(_) => "sign_in_failed",
            Self::NotEnabled(_) => "not_enabled",
            Self::AmbiguousReason { .. } => "ambiguous_reason",
            Self::UnknownReason { .. } => "unknown_reason",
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

    /// The error as output.
    pub fn body(&self) -> ErrorBody {
        ErrorBody {
            error: self.to_string(),
            status: self.status().to_owned(),
            retry_after: match self {
                Self::Blocked { until, .. } | Self::LimitReached { until, .. } => Some(*until),
                _ => None,
            },
            candidates: match self {
                Self::AmbiguousReason { candidates }
                | Self::UnknownReason { candidates }
                | Self::SlotTaken { candidates } => candidates.clone(),
                _ => Vec::new(),
            },
        }
    }

    pub(crate) fn from_reqwest(service: &'static str, error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout(service)
        } else {
            // The address has the search terms, which belong in no message.
            Self::Unavailable {
                service,
                reason: chain(&error.without_url()),
            }
        }
    }
}

/// The message of an error and its sources.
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

    #[test]
    fn describes_every_error_for_machines() {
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
                "you are not signed in, or your session has expired: run `doctolib login`, or update DOCTOLIB_SESSION if you use it",
            ),
            (
                Error::Keychain(keyring_core::Error::NoEntry),
                "keychain_error",
                "cannot access the keychain: No matching credential found",
            ),
            (
                Error::CodeRequired { refused: true },
                "code_required",
                "that code was not accepted. Doctolib sent the user a code by email: pass it on with the tool doctolib_login or `doctolib login --code <code>`",
            ),
            (
                Error::SignInFailed("x".into()),
                "sign_in_failed",
                "the sign-in failed: x",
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
                "Doctolib is blocking requests: try again after 2026-12-01T06:00:00Z",
            ),
            (
                limit,
                "limit_reached",
                "limit of 600 requests per hour to Doctolib reached: try again after 2026-12-01T06:00:00Z",
            ),
            (
                Error::State(io::Error::other("full")),
                "state_error",
                "cannot save the request history: full",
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
                "Doctolib did not respond in time",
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
}
