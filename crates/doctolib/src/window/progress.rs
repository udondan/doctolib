//! Tracks the progress of a sign-in and decides what to do next.

use std::sync::Arc;
use std::time::{Duration, Instant};

use doctolib_core::{Credentials, tr};

use super::exchange::Exchange;
use crate::terminal;

/// How long to wait for the page to respond to a code.
const PATIENCE: Duration = Duration::from_secs(8);
/// Maximum number of codes to try, so that the user doesn't get locked out.
const CODES: usize = 3;
/// How long a step may take before the user is asked to take a look.
const STUCK: Duration = Duration::from_secs(20);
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
    /// Time of the last step.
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

    /// The next step and the text to fill in, if there is one.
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
            let text = tr!(
                en: "That code was rejected.",
                de: "Dieser Code wurde abgelehnt.",
                fr: "Ce code a été refusé.",
                it: "Questo codice è stato rifiutato.",
            );
            eprintln!("{text}");
        }
        let text = tr!(
            en: "Enter the code Doctolib just emailed you:",
            de: "Geben Sie den Code ein, den Doctolib Ihnen gerade per E-Mail geschickt hat:",
            fr: "Saisissez le code que Doctolib vient de vous envoyer par e-mail :",
            it: "Inserisci il codice che Doctolib ti ha appena inviato via email:",
        );
        eprint!("{text} ");
        // Ignore anything typed before the prompt.
        while terminal::line().is_some() {}
    }

    /// Why an agent's sign-in can't continue. A user would sort it out in the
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
            Some("Doctolib rejected the codes")
        } else {
            waited(LONGEST).then_some("the user didn't complete the sign-in")
        }
    }

    /// Whether an agent's window needs the user's attention.
    pub(super) fn stuck(&self) -> bool {
        let long = self.moved.is_some_and(|moved| moved.elapsed() > STUCK);
        self.agent.is_some() && !self.asked && long
    }
}
