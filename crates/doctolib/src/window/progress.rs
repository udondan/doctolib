//! Tracks the progress of a sign-in and decides what to do next.

use std::sync::Arc;
use std::time::{Duration, Instant};

use doctolib_core::{Credentials, tr};

use super::exchange::Exchange;
use crate::agent::{CODES_REFUSED, PASSWORD_REFUSED, STUCK, UNFINISHED, code_refused, code_wanted};
use crate::terminal;

/// How long to wait for the page to respond to a code.
const PATIENCE: Duration = Duration::from_secs(8);
/// Maximum number of codes to try, so that the user doesn't get locked out.
const CODES: usize = 3;
/// How long a step may take before the user is asked to take a look.
const LONG: Duration = Duration::from_secs(20);
/// The same on a virtual screen, where nobody can. Servers may be slow.
const LONG_HIDDEN: Duration = Duration::from_secs(60);
/// Time limit for a sign-in started by an agent.
const LONGEST: Duration = Duration::from_secs(600);

/// What has been filled in so far.
#[derive(Default)]
pub(super) struct Progress {
    /// Completed steps. Each is only done once.
    steps: Vec<&'static str>,
    /// Time of the last code and number of codes sent.
    code: Option<Instant>,
    codes: usize,
    asked: bool,
    /// Whether Doctolib rejected the email or password.
    pub(super) refused: bool,
    /// Set if an agent started the sign-in instead of a user in a terminal.
    pub(super) agent: Option<Arc<Exchange>>,
    /// Whether the window is on a virtual screen.
    pub(super) hidden: bool,
    /// Why the sign-in can't go on, if something else than the page decided.
    pub(super) stopped: Option<&'static str>,
    /// Time of the last step.
    moved: Option<Instant>,
    /// What the page asked for last, for the log.
    page: String,
    /// The step that was last reported as slow.
    slow: Option<Instant>,
}

impl Progress {
    pub(super) fn for_agent(agent: Arc<Exchange>, hidden: bool) -> Self {
        Self {
            agent: Some(agent),
            hidden,
            moved: Some(Instant::now()),
            ..Self::default()
        }
    }

    /// The next step and the text to fill in, if there is one.
    pub(super) fn next(
        &mut self,
        page: &str,
        with: &Credentials,
    ) -> Option<(&'static str, String)> {
        if self.page != page {
            tracing::info!(page, "asked for");
            page.clone_into(&mut self.page);
        }
        let (page, refused) = match page.strip_suffix(" refused") {
            Some(page) => (page, true),
            None => (page, false),
        };
        match page {
            "choice" => self.once("choice", String::new),
            "username" if !refused => self.once("username", || with.email.clone()),
            "password" if !refused => self.once("password", || with.password().to_owned()),
            "username" | "password" if !self.refused => {
                self.refused = true;
                let text = tr!(
                    en: "Doctolib rejected the email or password. Please continue in the window.",
                    de: "Doctolib hat die E-Mail-Adresse oder das Passwort abgelehnt. Bitte machen Sie im Fenster weiter.",
                    fr: "Doctolib a refusé l'adresse e-mail ou le mot de passe. Veuillez continuer dans la fenêtre.",
                    it: "Doctolib ha rifiutato l'email o la password. Continua nella finestra.",
                );
                eprintln!("{text}");
                None
            }
            "code" => self.code(),
            _ => None,
        }
    }

    fn once(
        &mut self,
        step: &'static str,
        text: impl Fn() -> String,
    ) -> Option<(&'static str, String)> {
        let new = !self.steps.contains(&step);
        new.then(|| {
            self.steps.push(step);
            self.moved = Some(Instant::now());
            (step, text())
        })
    }

    /// Prompts for a code in the terminal without blocking, because the user
    /// may type it into the window instead.
    fn code(&mut self) -> Option<(&'static str, String)> {
        let waiting = self.code.is_some_and(|sent| sent.elapsed() < PATIENCE);
        if waiting || self.codes >= CODES {
            return None;
        }
        if !self.asked {
            self.asked = true;
            self.ask();
        }
        let code = match &self.agent {
            Some(agent) => agent.code()?,
            None => terminal::line()?,
        };
        let code: String = code.split_whitespace().collect();
        self.asked = false;
        self.moved = Some(Instant::now());
        if code.is_empty() {
            return None;
        }
        self.code = Some(Instant::now());
        self.codes += 1;
        Some(("code", code))
    }

    fn ask(&self) {
        let again = self.codes > 0;
        if let Some(agent) = &self.agent {
            return agent.ask(again);
        }
        if again {
            eprintln!("{}", code_refused());
        }
        eprint!("{} ", code_wanted());
        // Ignore anything typed before the prompt.
        while terminal::line().is_some() {}
    }

    /// Why an agent's sign-in can't continue. A user would sort it out in the
    /// window.
    pub(super) fn failed(&self) -> Option<&'static str> {
        self.agent.as_ref()?;
        let waited = |limit| self.moved.is_some_and(|moved| moved.elapsed() > limit);
        if self.stopped.is_some() {
            self.stopped
        } else if self.refused {
            Some(PASSWORD_REFUSED)
        } else if self.codes >= CODES && waited(PATIENCE) {
            Some(CODES_REFUSED)
        } else if self.hidden && self.stuck() {
            Some(STUCK)
        } else {
            waited(LONGEST).then_some(UNFINISHED)
        }
    }

    /// Whether the last step has taken long. Only true once per step.
    pub(super) fn slow(&mut self) -> bool {
        let long = self.moved.is_some_and(|moved| moved.elapsed() > LONG);
        let new = long && !self.asked && self.slow != self.moved;
        if new {
            self.slow = self.moved;
        }
        new
    }

    /// Whether an agent's window needs the user's attention.
    pub(super) fn stuck(&self) -> bool {
        let limit = if self.hidden { LONG_HIDDEN } else { LONG };
        let long = self.moved.is_some_and(|moved| moved.elapsed() > limit);
        self.agent.is_some() && !self.asked && long
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in that hasn't moved for this many seconds.
    fn waiting(hidden: bool, seconds: u64) -> Progress {
        let dir = tempfile::tempdir().unwrap();
        let agent = Exchange::listen(&dir.path().join("login.sock"));
        let mut progress = Progress::for_agent(agent.unwrap().unwrap(), hidden);
        progress.moved = Instant::now().checked_sub(Duration::from_secs(seconds));
        progress
    }

    #[test]
    fn gives_up_if_nobody_can_help() {
        for (hidden, seconds, stuck, failed) in [
            (false, 10, false, None),
            (false, 30, true, None),
            (false, 601, true, Some(UNFINISHED)),
            (true, 30, false, None),
            (true, 70, true, Some(STUCK)),
        ] {
            let progress = waiting(hidden, seconds);
            assert_eq!((progress.stuck(), progress.failed()), (stuck, failed));
        }
        // It isn't stuck while it's waiting for a code.
        let mut progress = waiting(true, 70);
        progress.asked = true;
        assert_eq!(progress.failed(), None);

        assert!(!progress.slow());
        progress.asked = false;
        assert!(progress.slow() && !progress.slow());

        // There's nothing to fill in on other pages.
        let with = Credentials::new(String::new(), String::new());
        assert!(progress.next("other", &with).is_none());
        progress.codes = CODES;
        assert_eq!(progress.failed(), Some(CODES_REFUSED));
        assert_eq!(Progress::default().failed(), None);
    }
}
