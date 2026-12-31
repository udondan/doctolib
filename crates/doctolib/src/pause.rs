//! Keeps `doctolib` from repeating a failed sign-in by itself, which could
//! lock the user's account or send them one email after another.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use doctolib_core::{Error, dirs, tr};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[cfg(sign_in_window)]
use crate::{agent, settings};

/// How long to wait if trying again might help.
const HOUR: Duration = Duration::from_hours(1);

/// Why the last sign-in failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reason {
    /// Doctolib rejected the email or password.
    Password,
    /// Doctolib rejected several codes.
    Codes,
    /// The page asked for something `doctolib` can't do.
    Stuck,
    /// Nobody entered the code.
    Unfinished,
}

#[cfg(sign_in_window)]
impl Reason {
    /// Why not to repeat a sign-in that ended with this reply.
    pub(crate) fn of(reply: &str) -> Option<Self> {
        match reply {
            agent::PASSWORD_REFUSED => Some(Self::Password),
            agent::CODES_REFUSED => Some(Self::Codes),
            agent::STUCK => Some(Self::Stuck),
            agent::UNFINISHED => Some(Self::Unfinished),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Pause {
    reason: Reason,
    since: Timestamp,
    /// Version of the files with the credentials, see
    /// [`Keychain::credentials_version`](doctolib_core::Keychain).
    files: Option<String>,
}

impl Pause {
    /// Whether it still applies. `automatic` means that nobody asked for the
    /// sign-in.
    fn applies(&self, now: Timestamp, automatic: bool, files: Option<&str>) -> bool {
        let recent = self.since + HOUR > now;
        let same = self.files.as_deref() == files;
        match self.reason {
            Reason::Password => same,
            Reason::Codes => true,
            Reason::Stuck => recent,
            Reason::Unfinished => recent && automatic,
        }
    }

    fn message(&self) -> String {
        match self.reason {
            Reason::Password => tr!(
                en: "Doctolib rejected the email or password last time, so doctolib doesn't try them again: the user has to correct them or run `doctolib login` in a terminal",
                de: "Doctolib hat die E-Mail-Adresse oder das Passwort beim letzten Mal abgelehnt, deshalb versucht doctolib es nicht noch einmal. Der Nutzer muss sie korrigieren oder `doctolib login` in einem Terminal ausführen",
                fr: "Doctolib a refusé l'adresse e-mail ou le mot de passe la dernière fois, doctolib ne réessaie donc pas : l'utilisateur doit les corriger ou lancer `doctolib login` dans un terminal",
                it: "l'ultima volta Doctolib ha rifiutato l'email o la password, quindi doctolib non riprova: l'utente deve correggerle o eseguire `doctolib login` in un terminale",
            ),
            Reason::Codes => tr!(
                en: "Doctolib rejected several codes last time, so doctolib doesn't try again: the user has to run `doctolib login` in a terminal",
                de: "Doctolib hat beim letzten Mal mehrere Codes abgelehnt, deshalb versucht doctolib es nicht noch einmal. Der Nutzer muss `doctolib login` in einem Terminal ausführen",
                fr: "Doctolib a refusé plusieurs codes la dernière fois, doctolib ne réessaie donc pas : l'utilisateur doit lancer `doctolib login` dans un terminal",
                it: "l'ultima volta Doctolib ha rifiutato più codici, quindi doctolib non riprova: l'utente deve eseguire `doctolib login` in un terminale",
            ),
            Reason::Stuck | Reason::Unfinished => tr!(
                en: "the last sign-in failed less than an hour ago, so doctolib doesn't try again yet: to sign in right away, the user can run `doctolib login` in a terminal",
                de: "Die letzte Anmeldung ist vor weniger als einer Stunde fehlgeschlagen, deshalb versucht doctolib es noch nicht wieder. Um sich sofort anzumelden, kann der Nutzer `doctolib login` in einem Terminal ausführen",
                fr: "la dernière connexion a échoué il y a moins d'une heure, doctolib ne réessaie donc pas encore : pour se connecter tout de suite, l'utilisateur peut lancer `doctolib login` dans un terminal",
                it: "l'ultimo accesso non è riuscito meno di un'ora fa, quindi doctolib non riprova ancora: per accedere subito, l'utente può eseguire `doctolib login` in un terminale",
            ),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(dirs::state()?.join("login.json"))
}

/// Remembers why a sign-in failed.
#[cfg(sign_in_window)]
pub(crate) fn record(reason: Reason, files: Option<String>) -> anyhow::Result<()> {
    let pause = Pause {
        reason,
        since: Timestamp::now(),
        files,
    };
    let text = serde_json::to_string(&pause)?;
    path().map_or(Ok(()), |path| settings::replace(&path, &text))
}

/// Forgets the last failure, because the user is signed in.
pub(crate) fn clear() {
    // Fails if there was none.
    let _ = path().map(fs::remove_file);
}

/// Fails if `doctolib` must not sign in by itself right now.
pub(crate) fn check(automatic: bool, files: Option<&str>) -> Result<(), Error> {
    let stored = path().and_then(|path| fs::read_to_string(path).ok());
    let pause = stored.and_then(|text| serde_json::from_str::<Pause>(&text).ok());
    let pause = pause.filter(|pause| pause.applies(Timestamp::now(), automatic, files));
    pause.map_or(Ok(()), |pause| Err(Error::SignInFailed(pause.message())))
}

#[cfg(test)]
mod tests {
    use doctolib_core::Lang;

    use super::*;

    #[test]
    #[cfg(sign_in_window)]
    fn pauses_after_failures_only() {
        for (reply, expected) in [
            (agent::PASSWORD_REFUSED, Some(Reason::Password)),
            (agent::CODES_REFUSED, Some(Reason::Codes)),
            (agent::STUCK, Some(Reason::Stuck)),
            (agent::UNFINISHED, Some(Reason::Unfinished)),
            (agent::BLOCKED, None),
        ] {
            assert_eq!(Reason::of(reply), expected);
        }
    }

    #[test]
    fn waits_until_trying_again_makes_sense() {
        let since: Timestamp = "2026-12-01T06:00:00Z".parse().unwrap();
        let (soon, later) = (since + HOUR / 2, since + HOUR);
        let cases = [
            // Same files: soon, soon by itself, later. Then with new files.
            (Reason::Password, [true, true, true], false),
            (Reason::Codes, [true, true, true], true),
            (Reason::Stuck, [true, true, false], true),
            (Reason::Unfinished, [false, true, false], false),
        ];
        for (reason, expected, changed) in cases {
            let files = Some("1".to_owned());
            let pause = Pause {
                reason,
                since,
                files,
            };
            let same = |now, automatic| pause.applies(now, automatic, Some("1"));
            let found = [same(soon, false), same(soon, true), same(later, true)];
            assert_eq!(found, expected, "{reason:?}");
            assert_eq!(pause.applies(soon, false, Some("2")), changed, "{reason:?}");
            for lang in Lang::ALL {
                let text = lang.within(|| pause.message());
                assert!(text.contains("`doctolib login`"), "{text}");
            }
            let text = serde_json::to_string(&pause).unwrap();
            assert_eq!(serde_json::from_str::<Pause>(&text).unwrap(), pause);
        }
    }
}
