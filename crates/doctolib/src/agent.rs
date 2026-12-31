//! Sign-in in a separate process, for agents, which have no terminal to type
//! into, and for servers, which have no screen.
//!
//! A separate process owns the sign-in window, fills in the saved credentials
//! and listens on a socket. If Doctolib emails a code, the sign-in waits until
//! a second call passes that code along. Only the code travels over the
//! socket, never the password or a cookie. If the user has just entered their
//! password, the process gets it on stdin.

use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::Path;

use anyhow::Context as _;
use doctolib_core::account::ENV_SESSION;
use doctolib_core::model::SignedIn;
use doctolib_core::secrets::{ENV_EMAIL_FILE, ENV_PASSWORD_FILE};
use doctolib_core::{Client, Config, Country, Credentials, Error, Keychain, Lang, dirs, tr};

use crate::credentials::{self, interrupted};
use crate::pause;
use crate::settings::{self, AGENT_BOOKING, AGENT_DOCUMENTS, AGENT_LOGIN, Settings};
use crate::terminal;
use crate::window;

/// Replies from the window process. Anything else is an error message.
pub(crate) const SIGNED_IN: &str = "signed_in";
pub(crate) const CODE_REQUIRED: &str = "code_required";
pub(crate) const CODE_REFUSED: &str = "code_refused";
pub(crate) const PASSWORD_REFUSED: &str = "password_refused";
pub(crate) const CODES_REFUSED: &str = "codes_refused";
/// The page asks for something `doctolib` can't do.
pub(crate) const STUCK: &str = "stuck";
/// Nobody completed the sign-in.
pub(crate) const UNFINISHED: &str = "unfinished";
/// The sign-in hasn't got anywhere yet.
pub(crate) const WORKING: &str = "working";
/// Doctolib refused a request.
pub(crate) const BLOCKED: &str = "blocked";

/// Who wants to sign in.
#[derive(Debug, Clone)]
enum Who {
    /// The user in a terminal, with these credentials.
    User(Credentials),
    /// An agent, using the saved credentials. The window is in this language,
    /// if the user has chosen one.
    Agent(Option<Lang>),
    /// `doctolib` itself, because the session has expired.
    Nobody,
}

/// Starts a process without a console, which would close along with it:
/// `DETACHED_PROCESS` and `CREATE_NEW_PROCESS_GROUP`.
#[cfg(windows)]
const DETACHED: u32 = 0x8 | 0x200;

/// Name of the socket in the state directory. Each site has its own sign-in.
pub(crate) fn socket(country: Country) -> String {
    if country == Country::Germany {
        return "login.sock".to_owned();
    }
    format!("login-{}.sock", country.code())
}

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

fn set(env: &impl Fn(&str) -> Option<String>, name: &str) -> bool {
    env(name).is_some_and(|value| !value.is_empty())
}

/// Signs in again after the session has expired, if the user has provided
/// files with their credentials and allows it.
pub(crate) async fn renew(
    env: &impl Fn(&str) -> Option<String>,
    country: Country,
) -> Result<(), Error> {
    let given = set(env, ENV_EMAIL_FILE) && set(env, ENV_PASSWORD_FILE);
    let possible = given && !set(env, ENV_SESSION) && window::check(env).is_ok();
    if !possible || allowed(env, AGENT_LOGIN).is_err() {
        return Err(Error::LoginRequired);
    }
    talk_to_window(country, Who::Nobody, None).await.map(drop)
}

/// Signs in for the user in a terminal on a computer without a screen.
pub(crate) async fn from_terminal(country: Country) -> anyhow::Result<SignedIn> {
    let keychain = storage()?;
    let saved = keychain.credentials()?;
    let new = saved.is_none();
    let question = tr!(
        en: "Doctolib email:",
        de: "E-Mail-Adresse bei Doctolib:",
        fr: "Adresse e-mail Doctolib :",
        it: "Email di Doctolib:",
    );
    let with = match saved {
        None => credentials::ask(&question).await?,
        saved => saved,
    };
    let with = with.with_context(interrupted)?;
    let text = tr!(
        en: "Signing in. This can take a minute.",
        de: "Sie werden angemeldet. Das kann eine Minute dauern.",
        fr: "Connexion en cours. Cela peut prendre une minute.",
        it: "Accesso in corso. Può richiedere un minuto.",
    );
    eprintln!("{text}");
    let mut code = None;
    let done = loop {
        let refused = match talk_to_window(country, Who::User(with.clone()), code).await {
            Err(Error::CodeRequired { refused }) => refused,
            done => break done?,
        };
        if refused {
            eprintln!("\n{}", code_refused());
        }
        let answer = terminal::ask(&code_wanted()).await?.unwrap_or_default();
        let answer: String = answer.split_whitespace().collect();
        anyhow::ensure!(!answer.is_empty(), interrupted());
        code = Some(answer);
    };
    if new {
        credentials::offer_to_save(&keychain, &with, terminal::ask).await?;
    }
    Ok(done)
}

pub(crate) fn code_refused() -> String {
    tr!(
        en: "That code was rejected.",
        de: "Dieser Code wurde abgelehnt.",
        fr: "Ce code a été refusé.",
        it: "Questo codice è stato rifiutato.",
    )
}

pub(crate) fn code_wanted() -> String {
    tr!(
        en: "Enter the code Doctolib just emailed you:",
        de: "Geben Sie den Code ein, den Doctolib Ihnen gerade per E-Mail geschickt hat:",
        fr: "Saisissez le code que Doctolib vient de vous envoyer par e-mail :",
        it: "Inserisci il codice che Doctolib ti ha appena inviato via email:",
    )
}

/// Where the session is saved. Servers usually have no keychain.
fn storage() -> Result<Keychain, Error> {
    Keychain::open(&crate::env).map_err(|_| {
        failed(tr!(
            en: "there is no keychain to save the session in: to use a file instead, set DOCTOLIB_SESSION_FILE to its path",
            de: "Es gibt keinen Schlüsselbund, in dem die Sitzung gespeichert werden kann. Um stattdessen eine Datei zu verwenden, setzen Sie DOCTOLIB_SESSION_FILE auf deren Pfad",
            fr: "il n'y a pas de trousseau où enregistrer la session : pour utiliser un fichier à la place, définissez DOCTOLIB_SESSION_FILE avec son chemin",
            it: "non c'è un portachiavi in cui salvare la sessione: per usare un file, imposta DOCTOLIB_SESSION_FILE sul suo percorso",
        ))
    })
}

/// Signs in with the saved credentials, or continues a sign-in with a code.
pub(crate) async fn sign_in(
    env: &impl Fn(&str) -> Option<String>,
    country: Country,
    code: Option<String>,
    lang: Option<Lang>,
) -> Result<SignedIn, Error> {
    allowed(env, AGENT_LOGIN)?;
    if set(env, ENV_SESSION) {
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
    talk_to_window(country, Who::Agent(lang), code).await
}

/// Runs [`exchange`], which blocks, on another thread.
async fn talk_to_window(
    country: Country,
    who: Who,
    code: Option<String>,
) -> Result<SignedIn, Error> {
    let homeless = settings::homeless();
    let dir = dirs::state().ok_or_else(|| failed(homeless))?;
    let ask = move || exchange(country, &dir.join(socket(country)), &who, code.as_deref());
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
fn exchange(
    country: Country,
    socket: &Path,
    who: &Who,
    code: Option<&str>,
) -> Result<SignedIn, Error> {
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
        (None, None) => begin(country, socket, who)?,
    };
    // Each reply takes up to a minute.
    let second = (reply == WORKING).then(|| talk(socket, "").unwrap_or_default());
    let reply = second.unwrap_or(reply);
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
        BLOCKED => {
            let refusal = client(country)?.check_allowed().err();
            Err(refusal.unwrap_or(failed(BLOCKED.to_owned())))
        }
        reason => Err(failed(explained(reason, who))),
    }
}

/// Explains a reply that stands for a failure. Other replies already are
/// explanations.
fn explained(reply: &str, who: &Who) -> String {
    let files = set(&crate::env, ENV_EMAIL_FILE) && set(&crate::env, ENV_PASSWORD_FILE);
    match (reply, who) {
        (PASSWORD_REFUSED, _) if files => tr!(
            en: "Doctolib rejected the email or password: correct the files that {ENV_EMAIL_FILE} and {ENV_PASSWORD_FILE} refer to",
            de: "Doctolib hat die E-Mail-Adresse oder das Passwort abgelehnt. Korrigieren Sie die Dateien, auf die {ENV_EMAIL_FILE} und {ENV_PASSWORD_FILE} verweisen",
            fr: "Doctolib a refusé l'adresse e-mail ou le mot de passe : corrigez les fichiers indiqués par {ENV_EMAIL_FILE} et {ENV_PASSWORD_FILE}",
            it: "Doctolib ha rifiutato l'email o la password: correggi i file indicati da {ENV_EMAIL_FILE} e {ENV_PASSWORD_FILE}",
        ),
        (PASSWORD_REFUSED, Who::User(_)) => tr!(
            en: "Doctolib rejected the email or password",
            de: "Doctolib hat die E-Mail-Adresse oder das Passwort abgelehnt",
            fr: "Doctolib a refusé l'adresse e-mail ou le mot de passe",
            it: "Doctolib ha rifiutato l'email o la password",
        ),
        (PASSWORD_REFUSED, _) => tr!(
            en: "Doctolib rejected the saved email or password: the user has to run `doctolib login` in a terminal",
            de: "Doctolib hat die gespeicherte E-Mail-Adresse oder das Passwort abgelehnt. Der Nutzer muss `doctolib login` in einem Terminal ausführen",
            fr: "Doctolib a refusé l'adresse e-mail ou le mot de passe enregistrés : l'utilisateur doit lancer `doctolib login` dans un terminal",
            it: "Doctolib ha rifiutato l'email o la password salvate: l'utente deve eseguire `doctolib login` in un terminale",
        ),
        (CODES_REFUSED, _) => tr!(
            en: "Doctolib rejected the codes",
            de: "Doctolib hat die Codes abgelehnt",
            fr: "Doctolib a refusé les codes",
            it: "Doctolib ha rifiutato i codici",
        ),
        (STUCK, _) => tr!(
            en: "Doctolib's sign-in page didn't respond, or asks for something doctolib can't do, such as solving a captcha",
            de: "Die Anmeldeseite von Doctolib hat nicht reagiert oder verlangt etwas, das doctolib nicht kann, zum Beispiel ein Captcha zu lösen",
            fr: "la page de connexion de Doctolib n'a pas répondu, ou demande quelque chose que doctolib ne sait pas faire, comme résoudre un captcha",
            it: "la pagina di accesso di Doctolib non ha risposto oppure chiede qualcosa che doctolib non può fare, ad esempio risolvere un captcha",
        ),
        (UNFINISHED, _) => tr!(
            en: "the user didn't complete the sign-in",
            de: "Der Nutzer hat die Anmeldung nicht abgeschlossen",
            fr: "l'utilisateur n'a pas terminé la connexion",
            it: "l'utente non ha completato l'accesso",
        ),
        (WORKING, _) => tr!(
            en: "the sign-in is taking too long: try again in a minute",
            de: "Die Anmeldung dauert zu lange. Versuchen Sie es in einer Minute erneut",
            fr: "la connexion prend trop de temps : réessayez dans une minute",
            it: "l'accesso richiede troppo tempo: riprova tra un minuto",
        ),
        (other, _) => other.to_owned(),
    }
}

fn client(country: Country) -> Result<Client, Error> {
    Client::new(&Config::new(country, &crate::env))
}

/// Sends a line and returns the reply, or `None` if nothing is listening.
pub(crate) fn talk(socket: &Path, line: &str) -> Option<String> {
    #[cfg(unix)]
    let stream = std::os::unix::net::UnixStream::connect(socket);
    #[cfg(windows)]
    let stream = uds_windows::UnixStream::connect(socket);
    let mut stream = stream.ok()?;
    let mut reply = String::new();
    // The window replies within a minute. Don't wait for it to close the
    // connection, because on Windows, that sometimes goes unnoticed.
    let _ = stream
        .set_read_timeout(Some(std::time::Duration::from_secs(75)))
        .and_then(|()| writeln!(stream, "{line}"))
        .and_then(|()| BufReader::new(&mut stream).read_line(&mut reply));
    Some(reply.trim_end().to_owned())
}

/// Starts the window process if that's all right, and returns its first reply.
fn begin(country: Country, socket: &Path, who: &Who) -> Result<String, Error> {
    window::check(&crate::env).map_err(failed)?;
    let screenless = window::screenless(&crate::env);
    if screenless {
        client(country)?.check_allowed()?;
        storage()?;
    }
    let files = Keychain::open(&crate::env).ok();
    let files = files.and_then(|keychain| keychain.credentials_version());
    if (screenless || files.is_some()) && !matches!(who, Who::User(_)) {
        pause::check(matches!(who, Who::Nobody), files.as_deref())?;
    }
    start(country, socket, who)
}

fn start(country: Country, socket: &Path, who: &Who) -> Result<String, Error> {
    use std::process::{Command, Stdio};

    let program = std::env::current_exe();
    let child = program.and_then(|program| {
        let mut window = Command::new(program);
        window
            .args(["--country", country.code(), "login", "--window"])
            .args(match who {
                Who::Agent(Some(lang)) => vec!["--lang", lang.code()],
                _ => Vec::new(),
            })
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The process has to outlive the command that started it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut window, 0);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            // Otherwise, whoever reads this command's output would have to wait
            // until the window closes.
            window.creation_flags(DETACHED).inherit_handles(false);
        }
        if window::screenless(&crate::env) {
            window.env(settings::ENV_LANG, Lang::current().code());
        }
        window.spawn()
    });
    let mut child = child.map_err(|error| failed(format!("{}: {error}", no_window())))?;
    if let (Some(mut stdin), Who::User(with)) = (child.stdin.take(), who) {
        // If this fails, the process has quit, which is noticed below.
        let _ = write!(stdin, "{}\n{}", with.email, with.password());
    }
    for _ in 0..300 {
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
    Err(failed(no_window()))
}

pub(crate) fn no_window() -> String {
    tr!(
        en: "can't open the sign-in window",
        de: "Das Anmeldefenster lässt sich nicht öffnen",
        fr: "impossible d'ouvrir la fenêtre de connexion",
        it: "impossibile aprire la finestra di accesso",
    )
}

/// Reads the credentials that [`start`] passes to the window process.
pub(crate) fn given(mut input: impl Read) -> std::io::Result<Option<Credentials>> {
    let mut text = String::new();
    input.read_to_string(&mut text)?;
    let with = text.split_once('\n');
    Ok(with.map(|(email, password)| Credentials::new(email.to_owned(), password.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_every_failure() {
        let user = Who::User(Credentials::new("a@example.org".to_owned(), String::new()));
        for lang in Lang::ALL {
            for reply in [PASSWORD_REFUSED, CODES_REFUSED, STUCK, UNFINISHED, WORKING] {
                for who in [&user, &Who::Agent(None)] {
                    let text = lang.within(|| explained(reply, who));
                    assert!(text.contains(' '), "{text}");
                }
            }
        }
        assert_eq!(explained("something else", &user), "something else");
    }
}
