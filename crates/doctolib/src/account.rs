//! `doctolib login` and `doctolib logout`.

use std::io::{Read, Write};

use doctolib_core::{Account, Client, Config, Error, Keychain};
use serde::Serialize;

use crate::output::{self, Format};
use crate::text;

/// How to copy the cookie, for the help.
pub(crate) const HOW: &str = "\
On macOS, `doctolib login` opens a window to sign in, and nothing else is needed.

If you use Firefox, sign in at https://www.doctolib.de there, keep it open, wait
half a minute, and run `doctolib login --from firefox`.

Else, and in a remote shell, use the cookie that keeps your browser signed in,
since Doctolib does not let programs sign in with a password:

1. Sign in at https://www.doctolib.de in your browser, then open this page,
   which only shows technical text:
   https://www.doctolib.de/authn/patient/realms/doctolib-patient/.well-known/openid-configuration
2. Open the developer tools and copy the cookie KEYCLOAK_IDENTITY:
   Safari:  Develop > Show Web Inspector > Storage > Cookies
   Chrome:  View > Developer > Developer Tools > Application > Cookies
   Firefox: Tools > Browser Tools > Web Developer Tools > Storage > Cookies
   Or reload the page in the Network tab and copy the request as cURL.
3. Pass the clipboard to doctolib:
   macOS:   pbpaste | doctolib login
   Linux:   wl-paste | doctolib login    (or: xclip -o -selection clipboard)
   Windows: Get-Clipboard | doctolib login

The cookie gives access to your account like a password. doctolib stores it in
the keychain and sends it to Doctolib only. Clear the clipboard afterwards.";

/// The result of `logout`.
#[derive(Debug, Serialize)]
pub(crate) struct SignedOut {
    /// Whether there was a sign-in to remove.
    pub(crate) removed: bool,
}

/// The text with the cookie. A terminal cuts long lines, and would show it.
pub(crate) fn input(terminal: bool, mut from: impl Read) -> anyhow::Result<String> {
    anyhow::ensure!(!terminal, "pass the cookie on stdin\n\n{HOW}");
    let mut text = Vec::new();
    from.read_to_end(&mut text)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

pub(crate) async fn login(
    config: &Config,
    keychain: Result<Keychain, Error>,
    input: &str,
    format: Format,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let client = Client::new(config)?;
    if input.trim().is_empty() {
        let message = "the input is empty, see `doctolib login --help`".to_owned();
        return Err(Error::InvalidInput(message).into());
    }
    let result = Account::login(&client, config, &keychain?, input).await?;
    output::show(&result, format, out, text::signed_in)
}

pub(crate) fn logout(
    keychain: Result<Keychain, Error>,
    format: Format,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let removed = keychain?.delete()?;
    output::show(&SignedOut { removed }, format, out, text::signed_out)
}

#[cfg(test)]
mod tests {
    use std::io;

    use doctolib_core::Country;
    use keyring_core::mock;

    use super::*;

    #[test]
    fn reads_only_from_a_pipe() {
        let error = input(true, io::empty()).unwrap_err().to_string();
        assert!(error.contains("pbpaste | doctolib login"), "{error}");
        assert_eq!(input(false, "text".as_bytes()).unwrap(), "text");
    }

    #[tokio::test]
    async fn signs_in_and_out() {
        let app = axum::Router::new()
            .fallback(|| async { [("set-cookie", "_doctolib_idp_access_token=x; Path=/")] });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut config = Config::new(Country::Germany, &|_| None);
        config.base_url = format!("http://{}", listener.local_addr().unwrap());
        config.state_dir = None;
        tokio::spawn(async move { axum::serve(listener, app).await });
        let keychain = Keychain::with_store(mock::Store::new().unwrap());

        let open = || Ok(keychain.clone());
        let mut out = Vec::new();
        let text = "KEYCLOAK_IDENTITY=eyJhbGci.x.sig";
        let done = login(&config, open(), text, Format::Text, &mut out).await;
        done.unwrap();
        assert!(keychain.get().unwrap().is_some());
        logout(open(), Format::Text, &mut out).unwrap();
        logout(open(), Format::Text, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "signed in\nremoved the sign-in from the keychain\nnobody was signed in\n"
        );
    }
}
