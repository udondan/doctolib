//! Stands in for the sign-in window on systems where there is none.

use doctolib_core::{Config, Credentials, Error, Keychain, tr};

/// Explains why there is no window.
pub(crate) fn check(_: &impl Fn(&str) -> Option<String>) -> Result<(), String> {
    Err(tr!(
        en: "this only works on macOS and in the Docker image: the user has to run `doctolib login` in a terminal",
        de: "Das funktioniert nur unter macOS und im Docker-Image. Der Nutzer muss `doctolib login` in einem Terminal ausführen",
        fr: "cela ne fonctionne que sous macOS et dans l'image Docker : l'utilisateur doit lancer `doctolib login` dans un terminal",
        it: "funziona solo su macOS e nell'immagine Docker: l'utente deve eseguire `doctolib login` in un terminale",
    ))
}

pub(crate) fn screenless(_: &impl Fn(&str) -> Option<String>) -> bool {
    false
}

#[expect(clippy::unused_async, reason = "like the real one")]
pub(crate) async fn sign_in(_: &str, _: &Keychain) -> anyhow::Result<String> {
    anyhow::bail!(check(&|_| None).err().unwrap_or_default())
}

#[expect(clippy::unused_async, reason = "like the real one")]
pub(crate) async fn serve(
    _: &Config,
    _: Result<Keychain, Error>,
    _: Option<Credentials>,
) -> anyhow::Result<()> {
    Ok(())
}
