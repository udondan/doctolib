//! Sign-in for agents, which have no terminal to type into.
//!
//! A separate process owns the sign-in window, fills in the saved credentials
//! and listens on a socket. If Doctolib emails a code, the sign-in waits until
//! a second call passes that code along. Only the code travels over the
//! socket, never the password or a cookie.

use std::path::Path;

use doctolib_core::model::SignedIn;
use doctolib_core::{Error, Lang, dirs, tr};

use crate::settings::{self, AGENT_BOOKING, AGENT_DOCUMENTS, AGENT_LOGIN, Settings};

/// Replies from the window process. Anything else is an error message.
pub(crate) const SIGNED_IN: &str = "signed_in";
pub(crate) const CODE_REQUIRED: &str = "code_required";
pub(crate) const CODE_REFUSED: &str = "code_refused";

/// Name of the socket in the state directory.
pub(crate) const SOCKET: &str = "login.sock";

/// Checks that the user has enabled `setting` for agents.
pub(crate) fn allowed(env: &impl Fn(&str) -> Option<String>, setting: &str) -> Result<(), Error> {
    let settings = Settings::load(env);
    let settings = settings.map_err(|error| Error::InvalidInput(format!("{error:#}")))?;
    if settings.allows(setting) {
        return Ok(());
    }
    let what = match setting {
        AGENT_BOOKING => tr!(
            en: "agents aren't allowed to book or cancel appointments",
            de: "Agenten dürfen keine Termine buchen oder absagen",
            fr: "les agents n'ont pas le droit de prendre ou d'annuler des rendez-vous",
            it: "gli agenti non possono prenotare o disdire appuntamenti",
        ),
        AGENT_DOCUMENTS => tr!(
            en: "agents aren't allowed to access documents",
            de: "Agenten dürfen nicht auf Dokumente zugreifen",
            fr: "les agents n'ont pas accès aux documents",
            it: "gli agenti non possono accedere ai documenti",
        ),
        _ => tr!(
            en: "agents aren't allowed to sign in",
            de: "Agenten dürfen sich nicht anmelden",
            fr: "les agents n'ont pas le droit de se connecter",
            it: "gli agenti non possono effettuare l'accesso",
        ),
    };
    Err(Error::NotEnabled(tr!(
        en: "{what}: the user can enable this in a terminal with `doctolib config set {setting} on`",
        de: "{what}. Der Nutzer kann das in einem Terminal mit `doctolib config set {setting} on` erlauben",
        fr: "{what} : l'utilisateur peut l'autoriser dans un terminal avec `doctolib config set {setting} on`",
        it: "{what}: l'utente può consentirlo da un terminale con `doctolib config set {setting} on`",
    )))
}

/// Signs in with the saved credentials, or continues a sign-in with a code.
pub(crate) async fn sign_in(
    env: &impl Fn(&str) -> Option<String>,
    code: Option<String>,
    lang: Option<Lang>,
) -> Result<SignedIn, Error> {
    allowed(env, AGENT_LOGIN)?;
    if env(doctolib_core::account::ENV_SESSION).is_some_and(|given| !given.is_empty()) {
        let message = tr!(
            en: "signing in has no effect while DOCTOLIB_SESSION is set: the user has to update or unset it",
            de: "Solange DOCTOLIB_SESSION gesetzt ist, hat eine Anmeldung keine Wirkung. Der Nutzer muss die Variable aktualisieren oder entfernen",
            fr: "la connexion est sans effet tant que DOCTOLIB_SESSION est définie : l'utilisateur doit la mettre à jour ou la supprimer",
            it: "l'accesso non ha effetto finché DOCTOLIB_SESSION è impostata: l'utente deve aggiornarla o rimuoverla",
        );
        return Err(Error::InvalidInput(message));
    }
    let code = code.map(|code| code.split_whitespace().collect::<String>());
    let digits = |code: &String| (4..=10).contains(&code.len()) && is_number(code);
    if code.as_ref().is_some_and(|code| !digits(code)) {
        return Err(Error::InvalidInput(tr!(
            en: "the code must be a number",
            de: "Der Code muss eine Zahl sein",
            fr: "le code doit être un nombre",
            it: "il codice deve essere un numero",
        )));
    }
    let homeless = settings::homeless();
    let dir = dirs::state().ok_or_else(|| failed(homeless))?;
    let ask = move || exchange(&dir.join(SOCKET), code.as_deref(), lang);
    let reply = tokio::task::spawn_blocking(ask).await;
    let quit = tr!(
        en: "the sign-in process quit unexpectedly",
        de: "Der Anmeldevorgang wurde unerwartet beendet",
        fr: "le processus de connexion s'est arrêté de façon inattendue",
        it: "il processo di accesso si è interrotto in modo imprevisto",
    );
    reply.map_err(|_| failed(quit))?
}

fn is_number(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn failed(reason: String) -> Error {
    Error::SignInFailed(reason)
}

/// Asks the window process for its status or passes the code to it. Starts one
/// if none is running.
fn exchange(socket: &Path, code: Option<&str>, lang: Option<Lang>) -> Result<SignedIn, Error> {
    let reply = match (talk(socket, code.unwrap_or_default()), code) {
        (Some(reply), _) => reply,
        (None, Some(_)) => {
            return Err(failed(tr!(
                en: "no sign-in is waiting for a code: start a new one without a code",
                de: "Es wartet keine Anmeldung auf einen Code. Starten Sie eine neue ohne Code",
                fr: "aucune connexion n'attend de code : relancez-la sans code",
                it: "nessun accesso è in attesa di un codice: avviane uno nuovo senza codice",
            )));
        }
        (None, None) => start(socket, lang)?,
    };
    match reply.trim() {
        SIGNED_IN => Ok(SignedIn { signed_in: true }),
        CODE_REQUIRED => Err(Error::CodeRequired { refused: false }),
        CODE_REFUSED => Err(Error::CodeRequired { refused: true }),
        "" => Err(failed(tr!(
            en: "the sign-in window isn't responding",
            de: "Das Anmeldefenster reagiert nicht",
            fr: "la fenêtre de connexion ne répond pas",
            it: "la finestra di accesso non risponde",
        ))),
        reason => Err(failed(reason.to_owned())),
    }
}

/// Sends a line and returns the reply, or `None` if nothing is listening.
#[cfg(unix)]
fn talk(socket: &Path, line: &str) -> Option<String> {
    use std::io::{Read as _, Write as _};

    let mut stream = std::os::unix::net::UnixStream::connect(socket).ok()?;
    let mut reply = String::new();
    // The window replies within a minute.
    let _ = stream
        .set_read_timeout(Some(std::time::Duration::from_secs(75)))
        .and_then(|()| writeln!(stream, "{line}"))
        .and_then(|()| stream.read_to_string(&mut reply));
    Some(reply)
}

#[cfg(not(unix))]
fn talk(_: &Path, _: &str) -> Option<String> {
    None
}

/// Starts the window process and returns its first reply.
#[cfg(target_os = "macos")]
fn start(socket: &Path, lang: Option<Lang>) -> Result<String, Error> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    if !crate::window::possible(&crate::env) {
        return Err(failed(tr!(
            en: "can't open a window in a remote shell",
            de: "In einer Remote-Shell lässt sich kein Fenster öffnen",
            fr: "impossible d'ouvrir une fenêtre dans un shell distant",
            it: "impossibile aprire una finestra in una shell remota",
        )));
    }
    let program = std::env::current_exe();
    let child = program.and_then(|program| {
        Command::new(program)
            // Accounts are always German, regardless of the country being
            // searched.
            .args(["--country", "de", "login", "--window"])
            .args(lang.iter().flat_map(|lang| ["--lang", lang.code()]))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // The process has to outlive the command that started it.
            .process_group(0)
            .spawn()
    });
    let mut child = child.map_err(|error| {
        failed(tr!(
            en: "can't open a window: {error}",
            de: "Das Fenster lässt sich nicht öffnen: {error}",
            fr: "impossible d'ouvrir une fenêtre : {error}",
            it: "impossibile aprire una finestra: {error}",
        ))
    })?;
    for _ in 0..100 {
        if let Some(reply) = talk(socket, "") {
            // Reap the process so that it doesn't stay behind as a zombie of
            // the MCP server.
            std::thread::spawn(move || child.wait());
            return Ok(reply);
        }
        if child.try_wait().is_ok_and(|ended| ended.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(failed(tr!(
        en: "the sign-in window didn't open",
        de: "Das Anmeldefenster hat sich nicht geöffnet",
        fr: "la fenêtre de connexion ne s'est pas ouverte",
        it: "la finestra di accesso non si è aperta",
    )))
}

#[cfg(not(target_os = "macos"))]
fn start(_: &Path, _: Option<Lang>) -> Result<String, Error> {
    Err(failed(tr!(
        en: "this only works on macOS: the user has to run `doctolib login` in a terminal",
        de: "Das funktioniert nur unter macOS. Der Nutzer muss `doctolib login` in einem Terminal ausführen",
        fr: "cela ne fonctionne que sous macOS : l'utilisateur doit lancer `doctolib login` dans un terminal",
        it: "funziona solo su macOS: l'utente deve eseguire `doctolib login` in un terminale",
    )))
}
