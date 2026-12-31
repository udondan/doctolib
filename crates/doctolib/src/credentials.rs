//! Asks for the user's email and password in the terminal.

use anyhow::Context as _;
use doctolib_core::{Credentials, Error, Keychain, tr};

use crate::terminal;

pub(crate) fn interrupted() -> String {
    tr!(en: "interrupted", de: "Abgebrochen", fr: "interrompu", it: "interrotto")
}

/// Reports a failure without aborting: completing the sign-in matters more
/// than saving data for the next one.
pub(crate) fn noted<T: Default>(result: Result<T, Error>) -> T {
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        T::default()
    })
}

/// Asks for the email with this question, then for the password. Returns
/// `None` if the email is empty.
pub(crate) async fn ask(question: &str) -> anyhow::Result<Option<Credentials>> {
    let email = terminal::ask(question).await?;
    let email = email.with_context(interrupted)?.trim().to_owned();
    if email.is_empty() {
        return Ok(None);
    }
    let question = tr!(en: "Password:", de: "Passwort:", fr: "Mot de passe :", it: "Password:");
    let password = terminal::ask_hidden(&question).await?;
    let password = password.with_context(interrupted)?;
    anyhow::ensure!(
        !password.is_empty(),
        tr!(
            en: "the password is empty",
            de: "Das Passwort ist leer",
            fr: "le mot de passe est vide",
            it: "la password è vuota",
        )
    );
    Ok(Some(Credentials::new(email, password)))
}

/// Offers to save new credentials in the keychain. They are never saved in a
/// file.
pub(crate) async fn offer_to_save(
    keychain: &Keychain,
    with: &Credentials,
    ask: impl AsyncFn(&str) -> anyhow::Result<Option<String>>,
) -> anyhow::Result<()> {
    if keychain.is_file() {
        return Ok(());
    }
    let question = tr!(
        en: "Save your email and password in the keychain? Next time you'll need a code at most. [y/N]",
        de: "E-Mail-Adresse und Passwort im Schlüsselbund speichern? Beim nächsten Mal brauchen Sie dann höchstens einen Code. [j/N]",
        fr: "Enregistrer votre adresse e-mail et votre mot de passe dans le trousseau ? La prochaine fois, il vous faudra tout au plus un code. [o/N]",
        it: "Salvare email e password nel portachiavi? La prossima volta ti servirà al massimo un codice. [s/N]",
    );
    let keep = ask(&question).await?.unwrap_or_default();
    if terminal::is_yes(&keep) {
        noted(keychain.set_credentials(with));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use keyring_core::mock;

    use super::*;

    #[test]
    fn continues_after_a_failure() {
        assert!(noted(Ok(true)));
        assert!(!noted::<bool>(Err(Error::LoginRequired)));
    }

    #[tokio::test]
    async fn saves_credentials_only_if_wanted() {
        let keychain = Keychain::with_store(mock::Store::new().unwrap());
        let with = Credentials::new("a@example.org".to_owned(), String::new());
        for (answer, saved) in [(None, false), (Some("n"), false), (Some("y"), true)] {
            let ask = async |_: &str| Ok(answer.map(str::to_owned));
            offer_to_save(&keychain, &with, ask).await.unwrap();
            assert_eq!(keychain.credentials().unwrap().is_some(), saved);
        }
    }
}
