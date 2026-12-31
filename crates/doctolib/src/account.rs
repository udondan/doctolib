//! `doctolib login` and `doctolib logout`.

use std::io::{Read, Write};

use doctolib_core::{Account, Client, Config, Country, Error, Keychain, tr};
use serde::Serialize;

use crate::output::{self, Format};
use crate::pause;
use crate::text;

/// Instructions for copying the cookie, shown in the help.
#[expect(clippy::too_many_lines, reason = "the instructions in four languages")]
pub(crate) fn how(country: Country) -> String {
    let site = country.base_url();
    let command = match country {
        Country::Germany => "doctolib login".to_owned(),
        _ => format!("doctolib --country {} login", country.code()),
    };
    tr!(
        en: "`{command}` asks for your email and password, opens Doctolib's sign-in page
in a small window and fills them in. If Doctolib emails you a code, you'll be
asked for that too. Save your credentials in the keychain and next time you'll
need a code at most. To sign in manually in the window, leave the email empty.

In the Docker image, this works without a window. Set DOCTOLIB_SESSION_FILE to
the file that doctolib should keep your session in.

With Firefox, sign in at {site}, keep the browser open, wait
30 seconds and run `{command} --from firefox`.

Without a window, for example over SSH, copy the session cookie from your
browser:

1. Sign in at {site}, then open this page. It only shows
   technical data:
   {site}/authn/patient/realms/doctolib-patient/.well-known/openid-configuration
2. Open the developer tools and copy the KEYCLOAK_IDENTITY cookie:
   Safari:  Develop > Show Web Inspector > Storage > Cookies
   Chrome:  View > Developer > Developer Tools > Application > Cookies
   Firefox: Tools > Browser Tools > Web Developer Tools > Storage > Cookies
   Alternatively, reload the page in the Network tab and copy the request as
   cURL.
3. Pipe the clipboard into doctolib:
   macOS:   pbpaste | {command}
   Linux:   wl-paste | {command}    (or: xclip -o -selection clipboard)
   Windows: Get-Clipboard | {command}

Treat this cookie like a password, because it gives access to your account.
doctolib stores it in the keychain and sends it to Doctolib only. Clear your
clipboard when you're done.",
        de: "`{command}` fragt nach Ihrer E-Mail-Adresse und Ihrem Passwort, öffnet die
Anmeldeseite von Doctolib in einem kleinen Fenster und füllt sie aus. Schickt
Doctolib Ihnen einen Code per E-Mail, werden Sie auch danach gefragt. Speichern
Sie die Zugangsdaten im Schlüsselbund, dann brauchen Sie beim nächsten Mal
höchstens einen Code. Um sich selbst im Fenster anzumelden, lassen Sie die
E-Mail-Adresse leer.

Im Docker-Image funktioniert das ohne Fenster. Setzen Sie DOCTOLIB_SESSION_FILE
auf die Datei, in der doctolib Ihre Sitzung speichern soll.

Mit Firefox: Melden Sie sich auf {site} an, lassen Sie den
Browser geöffnet, warten Sie 30 Sekunden und führen Sie
`{command} --from firefox` aus.

Ohne Fenster, zum Beispiel über SSH, kopieren Sie das Sitzungs-Cookie aus Ihrem
Browser:

1. Melden Sie sich auf {site} an und öffnen Sie dann diese
   Seite. Sie zeigt nur technische Daten:
   {site}/authn/patient/realms/doctolib-patient/.well-known/openid-configuration
2. Öffnen Sie die Entwicklertools und kopieren Sie das Cookie KEYCLOAK_IDENTITY:
   Safari:  Entwickler > Webinformationen einblenden > Speicher > Cookies
   Chrome:  Anzeigen > Entwickler > Entwicklertools > Anwendung > Cookies
   Firefox: Extras > Browser-Werkzeuge > Werkzeuge für Web-Entwickler >
            Web-Speicher > Cookies
   Alternativ laden Sie die Seite im Tab \"Netzwerk\" neu und kopieren die Anfrage
   als cURL.
3. Übergeben Sie die Zwischenablage an doctolib:
   macOS:   pbpaste | {command}
   Linux:   wl-paste | {command}    (oder: xclip -o -selection clipboard)
   Windows: Get-Clipboard | {command}

Behandeln Sie dieses Cookie wie ein Passwort, denn es gibt Zugriff auf Ihr Konto.
doctolib speichert es im Schlüsselbund und sendet es nur an Doctolib. Leeren Sie
danach die Zwischenablage.",
        fr: "`{command}` demande votre adresse e-mail et votre mot de passe, ouvre la
page de connexion de Doctolib dans une petite fenêtre et la remplit. Si Doctolib
vous envoie un code par e-mail, il vous sera aussi demandé. Enregistrez vos
identifiants dans le trousseau : la prochaine fois, il vous faudra tout au plus
un code. Pour vous connecter vous-même dans la fenêtre, laissez l'adresse e-mail
vide.

Dans l'image Docker, cela fonctionne sans fenêtre. Indiquez dans
DOCTOLIB_SESSION_FILE le fichier où doctolib doit enregistrer votre session.

Avec Firefox, connectez-vous sur {site}, laissez le navigateur
ouvert, attendez 30 secondes et lancez `{command} --from firefox`.

Sans fenêtre, par exemple via SSH, copiez le cookie de session depuis votre
navigateur :

1. Connectez-vous sur {site}, puis ouvrez cette page. Elle
   n'affiche que des données techniques :
   {site}/authn/patient/realms/doctolib-patient/.well-known/openid-configuration
2. Ouvrez les outils de développement et copiez le cookie KEYCLOAK_IDENTITY :
   Safari :  Développement > Afficher l'inspecteur web > Stockage > Cookies
   Chrome :  Afficher > Options pour les développeurs > Outils de développement >
             Application > Cookies
   Firefox : Outils > Outils du navigateur > Outils de développement web >
             Stockage > Cookies
   Vous pouvez aussi recharger la page dans l'onglet Réseau et copier la requête
   au format cURL.
3. Transmettez le presse-papiers à doctolib :
   macOS :   pbpaste | {command}
   Linux :   wl-paste | {command}    (ou : xclip -o -selection clipboard)
   Windows : Get-Clipboard | {command}

Traitez ce cookie comme un mot de passe, car il donne accès à votre compte.
doctolib l'enregistre dans le trousseau et ne l'envoie qu'à Doctolib. Videz
ensuite le presse-papiers.",
        it: "`{command}` chiede email e password, apre la pagina di accesso di Doctolib
in una piccola finestra e la compila. Se Doctolib ti invia un codice via email,
ti verrà chiesto anche quello. Salva le credenziali nel portachiavi: la prossima
volta ti servirà al massimo un codice. Per accedere manualmente nella finestra,
lascia vuota l'email.

Nell'immagine Docker funziona senza finestra. Imposta DOCTOLIB_SESSION_FILE sul
file in cui doctolib deve salvare la sessione.

Con Firefox, accedi su {site}, lascia aperto il browser, attendi
30 secondi ed esegui `{command} --from firefox`.

Senza una finestra, ad esempio tramite SSH, copia il cookie di sessione dal
browser:

1. Accedi su {site}, poi apri questa pagina. Mostra solo dati
   tecnici:
   {site}/authn/patient/realms/doctolib-patient/.well-known/openid-configuration
2. Apri gli strumenti di sviluppo e copia il cookie KEYCLOAK_IDENTITY:
   Safari:  Sviluppo > Mostra Web Inspector > Archiviazione > Cookie
   Chrome:  Visualizza > Opzioni per sviluppatori > Strumenti per sviluppatori >
            Applicazione > Cookie
   Firefox: Strumenti > Strumenti del browser > Strumenti di sviluppo web >
            Archiviazione > Cookie
   In alternativa, ricarica la pagina nella scheda Rete e copia la richiesta come
   cURL.
3. Passa gli appunti a doctolib:
   macOS:   pbpaste | {command}
   Linux:   wl-paste | {command}    (oppure: xclip -o -selection clipboard)
   Windows: Get-Clipboard | {command}

Tratta questo cookie come una password, perché dà accesso al tuo account.
doctolib lo salva nel portachiavi e lo invia solo a Doctolib. Al termine, svuota
gli appunti.",
    )
}

/// Result of `logout`.
#[derive(Debug, Serialize)]
pub(crate) struct SignedOut {
    /// Whether a sign-in was removed.
    pub(crate) removed: bool,
    /// Whether saved credentials were removed.
    pub(crate) password_removed: bool,
}

/// Reads the text containing the cookie. Terminals truncate long lines and
/// would display it, so it has to be piped in.
pub(crate) fn input(
    country: Country,
    terminal: bool,
    mut from: impl Read,
) -> anyhow::Result<String> {
    if terminal {
        let how = how(country);
        anyhow::bail!(tr!(
            en: "pipe the cookie into this command\n\n{how}",
            de: "Übergeben Sie das Cookie über eine Pipe an diesen Befehl\n\n{how}",
            fr: "transmettez le cookie à cette commande via un pipe\n\n{how}",
            it: "passa il cookie a questo comando tramite una pipe\n\n{how}",
        ));
    }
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
        let message = tr!(
            en: "the input is empty, see `doctolib login --help`",
            de: "Die Eingabe ist leer, siehe `doctolib login --help`",
            fr: "aucune donnée reçue, voir `doctolib login --help`",
            it: "nessun dato ricevuto, vedi `doctolib login --help`",
        );
        return Err(Error::InvalidInput(message).into());
    }
    let result = Account::login(&client, config, &keychain?, input).await?;
    pause::clear();
    output::show(&result, format, out, text::signed_in)
}

pub(crate) fn logout(
    config: &Config,
    keychain: Result<Keychain, Error>,
    all: bool,
    format: Format,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let keychain = keychain?;
    let countries = Country::ALL.into_iter();
    let mut removed = false;
    for country in countries.filter(|country| all || *country == config.country) {
        let keychain = keychain.clone().for_country(country);
        removed |= keychain.delete()?;
        let _ = all.then(|| keychain.delete_device()).transpose()?;
    }
    let result = SignedOut {
        removed,
        password_removed: all && keychain.delete_credentials()?,
    };
    let forgotten = Client::new(config)?.forget_account();
    forgotten.map_err(Error::State)?;
    output::show(&result, format, out, text::signed_out)
}

#[cfg(test)]
mod tests {
    use std::io;

    use doctolib_core::{Credentials, Lang};
    use keyring_core::mock;

    use super::*;

    #[test]
    fn reads_only_from_a_pipe() {
        let error = input(Country::Germany, true, io::empty())
            .unwrap_err()
            .to_string();
        assert!(error.contains("pbpaste | doctolib login"), "{error}");
        for lang in Lang::ALL {
            let text = lang.within(|| how(Country::Italy));
            assert!(
                text.contains("pbpaste | doctolib --country it login"),
                "{text}"
            );
            assert!(text.contains("https://www.doctolib.it/authn/"), "{text}");
            assert!(!text.contains("doctolib.de"), "{text}");
        }
        assert_eq!(
            input(Country::Germany, false, "text".as_bytes()).unwrap(),
            "text"
        );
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
        logout(&config, open(), false, Format::Text, &mut out).unwrap();
        assert!(keychain.credentials().unwrap().is_some());
        assert!(keychain.device().unwrap().is_some());
        logout(&config, open(), true, Format::Text, &mut out).unwrap();
        assert!(keychain.device().unwrap().is_none());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Signed in.\nSigned out.\nYou weren't signed in.\nRemoved your saved email and password \
             from the keychain.\n"
        );
    }
}
