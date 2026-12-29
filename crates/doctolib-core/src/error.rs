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
    /// Doctolib refused a request, now or earlier, so nothing is sent for a
    /// while.
    #[error("Doctolib refuses requests from here, the next one is allowed after {until}")]
    Blocked { until: Timestamp },
    /// The own limit of requests is used up, so nothing is sent.
    #[error("the limit of {max} requests per {period} is used up until {until}")]
    LimitReached {
        max: usize,
        period: &'static str,
        until: Timestamp,
    },
    /// The times of the requests cannot be stored, so nothing is sent.
    #[error("cannot store the times of the requests: {0}")]
    State(io::Error),
    /// Doctolib has no such thing.
    #[error("not found: {0}")]
    NotFound(String),
    /// Doctolib cannot be reached or answered with an error status.
    #[error("Doctolib is unavailable: {0}")]
    Unavailable(String),
    #[error("Doctolib did not answer in time")]
    Timeout,
    /// An answer does not look as expected, maybe because Doctolib changed.
    #[error("unexpected answer of {path}: {reason}")]
    UnexpectedAnswer { path: String, reason: String },
}

impl Error {
    /// A stable name of the kind of error, like `blocked`.
    pub fn status(&self) -> &'static str {
        match self {
            Self::InvalidInput(_) => "invalid_input",
            Self::Blocked { .. } => "blocked",
            Self::LimitReached { .. } => "limit_reached",
            Self::State(_) => "state_error",
            Self::NotFound(_) => "not_found",
            Self::Unavailable(_) => "unavailable",
            Self::Timeout => "timeout",
            Self::UnexpectedAnswer { .. } => "unexpected_answer",
        }
    }

    /// The error as output.
    pub fn body(&self) -> ErrorBody {
        ErrorBody {
            error: self.to_string(),
            status: self.status().to_owned(),
            retry_after: match self {
                Self::Blocked { until } | Self::LimitReached { until, .. } => Some(*until),
                _ => None,
            },
        }
    }

    pub(crate) fn from_reqwest(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else {
            // The address has the search terms, which belong in no message.
            Self::Unavailable(chain(&error.without_url()))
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
        let limit = Error::LimitReached {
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
                Error::InvalidInput("empty".into()),
                "invalid_input",
                "empty",
            ),
            (
                Error::Blocked { until },
                "blocked",
                "Doctolib refuses requests from here, the next one is allowed after 2026-12-01T06:00:00Z",
            ),
            (
                limit,
                "limit_reached",
                "the limit of 600 requests per hour is used up until 2026-12-01T06:00:00Z",
            ),
            (
                Error::State(io::Error::other("full")),
                "state_error",
                "cannot store the times of the requests: full",
            ),
            (Error::NotFound("/x".into()), "not_found", "not found: /x"),
            (
                Error::Unavailable("500".into()),
                "unavailable",
                "Doctolib is unavailable: 500",
            ),
            (Error::Timeout, "timeout", "Doctolib did not answer in time"),
            (
                answer,
                "unexpected_answer",
                "unexpected answer of /x: no JSON",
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
