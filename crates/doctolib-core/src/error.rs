//! Errors, each with a stable [`Error::status`] for scripts and agents.

use std::io;

use jiff::Timestamp;

use crate::model::ErrorBody;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Invalid input, detected before sending anything.
    #[error("{0}")]
    InvalidInput(String),
    /// The user isn't signed in, or their session has expired.
    #[error(
        "you're not signed in or your session has expired: run `doctolib login`, or update \
         DOCTOLIB_SESSION if you use it"
    )]
    LoginRequired,
    /// The system keychain returned an error.
    #[error("can't access the keychain: {0}")]
    Keychain(#[from] keyring_core::Error),
    /// Doctolib emailed the user a code that is needed to continue.
    #[error(
        "{}Doctolib emailed the user a code: pass it to the doctolib_login tool or to `doctolib \
         login --code <code>`",
        if *.refused { "that code was rejected. " } else { "" }
    )]
    CodeRequired { refused: bool },
    /// An unattended sign-in failed.
    #[error("sign-in failed: {0}")]
    SignInFailed(String),
    /// The user hasn't given agents permission.
    #[error("{0}")]
    NotEnabled(String),
    /// More than one appointment type matches.
    #[error("more than one appointment type matches")]
    AmbiguousType { candidates: Vec<String> },
    /// No appointment type matches.
    #[error("no matching appointment type is available online")]
    UnknownType { candidates: Vec<String> },
    /// The slot isn't available or is already taken.
    #[error("that slot isn't available")]
    SlotTaken { candidates: Vec<String> },
    /// The booking has to be completed on the website. Nothing was booked.
    #[error("nothing was booked: {reason}. Please book on the website: {url}")]
    NeedsWebsite { reason: String, url: String },
    /// The practice requires the patient's address, which the account doesn't
    /// have.
    #[error(
        "nothing was booked: the practice requires the patient's address, but there is none in your \
         Doctolib account"
    )]
    AddressMissing,
    /// Doctolib may still be holding a reserved slot. It expires by itself.
    #[error("{reason}. The slot may still be reserved: please discard it on doctolib.de")]
    NotReleased { reason: String },
    #[error("Doctolib didn't cancel the appointment: {0}")]
    NotCanceled(String),
    /// The response to a booking or cancellation was lost.
    #[error(
        "Doctolib didn't confirm whether this worked: check your appointments before you try again"
    )]
    OutcomeUnknown,
    /// The service refused a request, just now or recently, so nothing is sent
    /// for a while.
    #[error("{service} is refusing requests: try again after {until}")]
    Blocked {
        service: &'static str,
        until: Timestamp,
    },
    /// Our own rate limit has been reached, so nothing is sent.
    #[error(
        "the limit of {max} requests per {period} to {service} has been reached: try again after \
         {until}"
    )]
    LimitReached {
        service: &'static str,
        max: usize,
        period: &'static str,
        until: Timestamp,
    },
    /// Request timestamps can't be saved, so nothing is sent.
    #[error("can't save the request history: {0}")]
    State(io::Error),
    /// Something doesn't exist, e.g. a location or a profile.
    #[error("not found: {0}")]
    NotFound(String),
    /// The profile exists but no longer offers online booking.
    #[error("no online booking: {0}")]
    Gone(String),
    /// The service can't be reached or returned an error.
    #[error("{service} is unavailable: {reason}")]
    Unavailable {
        service: &'static str,
        reason: String,
    },
    #[error("{0} didn't respond in time")]
    Timeout(&'static str),
    /// The response wasn't in the expected format. Doctolib may have changed
    /// something.
    #[error("unexpected response from {path}: {reason}")]
    UnexpectedAnswer { path: String, reason: String },
}

impl Error {
    /// Stable identifier of the error, e.g. `blocked`.
    pub fn status(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "invalid_input",
            Self::LoginRequired => "login_required",
            Self::Keychain(_) => "keychain_error",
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
}
