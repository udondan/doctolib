//! How far a sign-in in the window is, and what comes next.

use std::sync::Arc;
use std::time::{Duration, Instant};

use doctolib_core::Credentials;

use super::exchange::Exchange;
use crate::terminal;

/// How long the page can take to answer to a code.
const PATIENCE: Duration = Duration::from_secs(8);
/// The most codes to ask for, so that nobody gets locked out.
const CODES: usize = 3;
/// How long the page can take for a step before the user has to look.
const STUCK: Duration = Duration::from_secs(20);
/// How long a sign-in for an agent can take.
const LONGEST: Duration = Duration::from_secs(600);

/// What was filled in so far.
#[derive(Default)]
pub(super) struct Progress {
    /// The steps that are done, each once.
    steps: Vec<&'static str>,
    /// When the last code was sent, and how many were.
    code: Option<Instant>,
    codes: usize,
    asked: bool,
    /// Whether Doctolib refused the email or the password.
    pub(super) refused: bool,
    /// Who asked for the sign-in, if it is not the user in the terminal.
    pub(super) agent: Option<Arc<Exchange>>,
    /// When the last step was.
    moved: Option<Instant>,
}

impl Progress {
    pub(super) fn for_agent(agent: Arc<Exchange>) -> Self {
        Self {
            agent: Some(agent),
            moved: Some(Instant::now()),
            ..Self::default()
        }
    }

    /// The step to do now with its text, if there is one.
    pub(super) fn next(
        &mut self,
        page: &str,
        with: &Credentials,
    ) -> Option<(&'static str, String)> {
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
                eprintln!(
                    "Doctolib rejected the email or password. Please continue in the window."
                );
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

    /// Asks for a code in the terminal, without waiting for it: the user can
    /// also type it into the window.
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
            eprintln!("That code was not accepted.");
        }
        eprint!("Enter the code Doctolib just sent you: ");
        // Lines from before the question are no codes.
        while terminal::line().is_some() {}
    }

    /// Why a sign-in for an agent cannot go on. The user would do so in the
    /// window.
    pub(super) fn failed(&self) -> Option<&'static str> {
        self.agent.as_ref()?;
        let waited = |limit| self.moved.is_some_and(|moved| moved.elapsed() > limit);
        if self.refused {
            Some(
                "Doctolib rejected the saved email or password: the user has to run \
                 `doctolib login` in a terminal",
            )
        } else if self.codes >= CODES && waited(PATIENCE) {
            Some("Doctolib did not accept the codes")
        } else {
            waited(LONGEST).then_some("nobody completed it")
        }
    }

    /// Whether the user has to look at the window for an agent.
    pub(super) fn stuck(&self) -> bool {
        let long = self.moved.is_some_and(|moved| moved.elapsed() > STUCK);
        self.agent.is_some() && !self.asked && long
    }
}
