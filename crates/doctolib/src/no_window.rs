//! Stands in for the sign-in window in builds without one, such as the static
//! Linux binaries.

use doctolib_core::{Config, Credentials, Error, Keychain, tr};

/// Explains why there is no window.
pub(crate) fn check(_: &impl Fn(&str) -> Option<String>) -> Result<(), String> {
    Err(tr!(
        en: "this download of doctolib can't open a window: use the one for Linux desktops or the Docker image, or run `doctolib login` in a terminal",
        de: "Dieser Download von doctolib kann kein Fenster öffnen. Verwenden Sie den für Linux-Desktops oder das Docker-Image, oder führen Sie `doctolib login` in einem Terminal aus",
        fr: "cette version de doctolib ne peut pas ouvrir de fenêtre : utilisez celle pour les ordinateurs de bureau Linux ou l'image Docker, ou lancez `doctolib login` dans un terminal",
        it: "questa versione di doctolib non può aprire una finestra: usa quella per i desktop Linux o l'immagine Docker, oppure esegui `doctolib login` in un terminale",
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
