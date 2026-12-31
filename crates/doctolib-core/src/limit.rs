//! Rate limiting across all of the user's processes, i.e. the CLI and every
//! MCP server.
//!
//! Request timestamps are kept in a file. Before sending, a process reserves
//! the next available time slot under a lock and waits for it. After a
//! refusal, no process sends anything until the block expires.

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{Error, store};

const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

/// Rate limits for a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Name of the service, for messages.
    pub service: &'static str,
    /// Minimum time between requests.
    pub interval: Duration,
    pub per_hour: usize,
    pub per_day: usize,
    /// How long to pause after a refusal if the service doesn't specify a
    /// time.
    pub block: Duration,
}

impl Limits {
    /// Limits for Doctolib.
    pub const DOCTOLIB: Self = Self {
        service: "Doctolib",
        interval: Duration::from_secs(1),
        per_hour: 600,
        per_day: 2000,
        block: HOUR,
    };

    /// Limits for Nominatim, whose usage policy allows one request per second.
    /// We cache its results and rarely need it.
    pub const NOMINATIM: Self = Self {
        service: "Nominatim",
        interval: Duration::from_secs(1),
        per_hour: 60,
        per_day: 300,
        block: HOUR,
    };
}

/// Requests from the last 24 hours and the end of the current block.
#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    /// Timestamps in ascending order. The latest may be in the future if
    /// requests are waiting for their turn.
    requests: Vec<Timestamp>,
    blocked_until: Option<Timestamp>,
}

impl State {
    /// Fails if requests are blocked at `now`.
    fn check_block(&self, service: &'static str, now: Timestamp) -> Result<(), Error> {
        match self.blocked_until {
            Some(until) if until > now => Err(Error::Blocked { service, until }),
            _ => Ok(()),
        }
    }

    /// Reserves a time for the next request.
    fn reserve(&mut self, limits: &Limits, now: Timestamp) -> Result<Timestamp, Error> {
        self.check_block(limits.service, now)?;
        self.requests.retain(|time| *time + DAY > now);
        for (max, window, period) in [
            (limits.per_day, DAY, "day"),
            (limits.per_hour, HOUR, "hour"),
        ] {
            // The request that must drop out of the window before the next one
            // can be sent.
            let oldest = self.requests.iter().rev().nth(max.saturating_sub(1));
            if let Some(until) = oldest.map(|time| *time + window).filter(|end| *end > now) {
                return Err(Error::LimitReached {
                    service: limits.service,
                    max,
                    period,
                    until,
                });
            }
        }
        let next = self.requests.last().map(|last| *last + limits.interval);
        let time = next.map_or(now, |next| next.max(now));
        self.requests.push(time);
        Ok(time)
    }
}

/// Lets requests through at the permitted rate.
#[derive(Debug)]
pub struct Limiter {
    limits: Limits,
    /// `None` keeps the state in memory.
    file: Option<PathBuf>,
    /// State when no file is used.
    memory: Mutex<State>,
}

impl Limiter {
    pub fn new(limits: Limits, file: Option<PathBuf>) -> Self {
        Self {
            limits,
            file,
            memory: Mutex::default(),
        }
    }

    /// Waits until the next request may be sent. Fails if the limit has been
    /// reached or requests are blocked, even if the block starts during the
    /// wait.
    pub async fn wait(&self) -> Result<(), Error> {
        let now = Timestamp::now();
        let time = self.update(|state| state.reserve(&self.limits, now))??;
        // Never earlier than `now`.
        let wait = time.duration_since(now).unsigned_abs();
        if !wait.is_zero() {
            tracing::debug!(?wait, "waiting before the next request");
            tokio::time::sleep(wait).await;
            self.check()?;
        }
        Ok(())
    }

    /// Fails if requests are blocked.
    pub fn check(&self) -> Result<(), Error> {
        self.update(|state| state.check_block(self.limits.service, Timestamp::now()))?
    }

    /// Blocks all requests after a refusal, for `retry_after` or the default
    /// duration, whichever is longer. Returns the error to report.
    pub fn block(&self, retry_after: Option<Duration>) -> Error {
        let wait = retry_after.map_or(self.limits.block, |time| time.clamp(self.limits.block, DAY));
        let until = Timestamp::now() + wait;
        // Keep an earlier block if it lasts longer.
        let stored = self.update(|state| {
            let until = state.blocked_until.map_or(until, |old| old.max(until));
            state.blocked_until = Some(until);
            until
        });
        let service = self.limits.service;
        stored.map_or_else(|error| error, |until| Error::Blocked { service, until })
    }

    /// Updates the state while holding the lock shared by all processes.
    fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> Result<T, Error> {
        match &self.file {
            Some(file) => store::update(file, change).map_err(Error::State),
            None => Ok(change(
                &mut self.memory.lock().unwrap_or_else(PoisonError::into_inner),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        service: "Test",
        interval: Duration::from_secs(1),
        per_hour: 3,
        per_day: 5,
        block: HOUR,
    };

    fn start() -> Timestamp {
        "2026-12-01T06:00:00Z".parse().unwrap()
    }

    fn after(seconds: u64) -> Timestamp {
        start() + Duration::from_secs(seconds)
    }

    #[test]
    fn spaces_out_requests() {
        let mut state = State::default();
        assert_eq!(state.reserve(&LIMITS, start()).unwrap(), start());
        // Simultaneous requests get different times.
        assert_eq!(state.reserve(&LIMITS, start()).unwrap(), after(1));
        assert_eq!(state.reserve(&LIMITS, after(10)).unwrap(), after(10));
    }

    #[test]
    fn stops_at_the_limits() {
        let mut state = State::default();
        for second in [0, 10, 20] {
            state.reserve(&LIMITS, after(second)).unwrap();
        }
        let error = state.reserve(&LIMITS, after(30)).unwrap_err();
        assert_eq!(error.body().retry_after, Some(after(3600)));
        assert!(error.to_string().contains("3 requests per hour"));
        for second in [3600, 3610] {
            state.reserve(&LIMITS, after(second)).unwrap();
        }
        let error = state.reserve(&LIMITS, after(10_000)).unwrap_err();
        assert_eq!(error.body().retry_after, Some(after(24 * 3600)));
        assert!(error.to_string().contains("5 requests per day"));
        // A request frees up its slot after a day.
        state.reserve(&LIMITS, after(24 * 3600)).unwrap();
        assert_eq!(state.requests.len(), 5);
    }

    #[test]
    fn sends_nothing_while_blocked() {
        let mut state = State {
            blocked_until: Some(after(60)),
            ..State::default()
        };
        let error = state.reserve(&LIMITS, after(59)).unwrap_err();
        assert_eq!(error.status(), "blocked");
        assert_eq!(state.requests, []);
        state.reserve(&LIMITS, after(60)).unwrap();
    }

    #[tokio::test]
    async fn shares_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("requests.json");
        let limits = Limits {
            interval: Duration::from_millis(200),
            ..LIMITS
        };
        let limiter = || Limiter::new(limits, Some(file.clone()));
        let (one, two) = (limiter(), limiter());
        let started = std::time::Instant::now();
        one.wait().await.unwrap();
        two.wait().await.unwrap();
        assert!(started.elapsed() >= Duration::from_millis(190));

        // A block set by one limiter stops the other, even if it's already
        // waiting. The wait is long enough for slow machines.
        let interval = Duration::from_secs(1);
        let two = Limiter::new(Limits { interval, ..limits }, Some(file.clone()));
        let (waiting, _) = tokio::join!(two.wait(), async { one.block(None) });
        assert_eq!(waiting.unwrap_err().status(), "blocked");
        assert_eq!(limiter().wait().await.unwrap_err().status(), "blocked");
    }

    #[tokio::test]
    async fn keeps_the_state_in_memory_without_a_file() {
        let limiter = Limiter::new(LIMITS, None);
        limiter.wait().await.unwrap();
        for (retry_after, hours) in [
            (None, 1),
            (Some(1), 1),
            (Some(7200), 2),
            // The longer block wins.
            (None, 2),
            (Some(1 << 40), 24),
        ] {
            let error = limiter.block(retry_after.map(Duration::from_secs));
            let until = error.body().retry_after.unwrap();
            let left = until.duration_since(Timestamp::now()).as_secs_f64() / 3600.0;
            assert!((left - f64::from(hours)).abs() < 0.1, "{left} {hours}");
        }
        assert_eq!(limiter.wait().await.unwrap_err().status(), "blocked");
    }

    #[tokio::test]
    async fn sends_nothing_without_a_usable_state() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("requests.json");
        std::fs::write(&file, "nonsense").unwrap();
        let limiter = Limiter::new(LIMITS, Some(file));
        assert_eq!(limiter.wait().await.unwrap_err().status(), "state_error");
        assert_eq!(limiter.block(None).status(), "state_error");
        // Reading a directory as a file fails.
        let limiter = Limiter::new(LIMITS, Some(dir.path().to_owned()));
        assert_eq!(limiter.wait().await.unwrap_err().status(), "state_error");
    }
}
