//! `doctolib login` and `doctolib logout`.

use std::io::{Read, Write};

use doctolib_core::{Account, Client, Config, Error, Keychain};
use serde::Serialize;

use crate::output::{self, Format};
use crate::text;

/// How to copy the cookie, for the help.
pub(crate) const HOW: &str = "\
On macOS, `doctolib login` asks for your email and password, opens a window with
Doctolib's sign-in page and fills them in. If Doctolib sends you a code, it asks
for that too. If you save your email and password in the keychain, you need at
most a code next time. Leave the email empty to sign in manually in the window.

If you use Firefox, sign in at https://www.doctolib.de, keep Firefox open, wait
half a minute and run `doctolib login --from firefox`.

On other systems or in a remote shell, use the session cookie of your browser:

1. Sign in at https://www.doctolib.de in your browser, then open this page
   (it only shows technical text):
   https://www.doctolib.de/authn/patient/realms/doctolib-patient/.well-known/openid-configuration
2. Open the developer tools and copy the cookie KEYCLOAK_IDENTITY:
   Safari:  Develop > Show Web Inspector > Storage > Cookies
   Chrome:  View > Developer > Developer Tools > Application > Cookies
   Firefox: Tools > Browser Tools > Web Developer Tools > Storage > Cookies
   Or reload the page in the Network tab and copy the request as cURL.
3. Pipe the clipboard to doctolib:
   macOS:   pbpaste | doctolib login
   Linux:   wl-paste | doctolib login    (or: xclip -o -selection clipboard)
   Windows: Get-Clipboard | doctolib login

Treat the cookie like a password: it gives access to your account. doctolib
stores it in the keychain and only sends it to Doctolib. Clear the clipboard
afterwards.";

/// The result of `logout`.
#[derive(Debug, Serialize)]
pub(crate) struct SignedOut {
    /// Whether there was a sign-in to remove.
    pub(crate) removed: bool,
    /// Whether there were an email and a password to remove.
    pub(crate) password_removed: bool,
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
    all: bool,
    format: Format,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let keychain = keychain?;
    if all {
        keychain.delete_device()?;
    }
    let result = SignedOut {
        removed: keychain.delete()?,
        password_removed: all && keychain.delete_credentials()?,
    };
    output::show(&result, format, out, text::signed_out)
}

#[cfg(test)]
mod tests {
    use std::io;

    use doctolib_core::{Country, Credentials};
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
        let made_up = std::process::id().to_string();
        let credentials = Credentials::new("a@example.org".to_owned(), made_up.clone());
        keychain.set_credentials(&credentials).unwrap();
        keychain.set_device(&made_up).unwrap();
        logout(open(), false, Format::Text, &mut out).unwrap();
        assert!(keychain.credentials().unwrap().is_some());
        assert!(keychain.device().unwrap().is_some());
        logout(open(), true, Format::Text, &mut out).unwrap();
        assert!(keychain.device().unwrap().is_none());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Signed in.\nSigned out.\nYou were not signed in.\n\
             Removed the saved email and password from the keychain.\n"
        );
    }
}
