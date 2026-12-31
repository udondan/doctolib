//! The sign-in for agents, which have no terminal to type into.
//!
//! A process of its own has the window, fills in what the keychain has, and
//! listens on a socket. If Doctolib sends a code, the sign-in waits there, and
//! a second call passes the code on. Only the code goes over the socket, never
//! the password or a cookie.

use std::path::Path;

use doctolib_core::model::SignedIn;
use doctolib_core::{Error, dirs};

use crate::settings::{AGENT_BOOKING, AGENT_DOCUMENTS, AGENT_LOGIN, Settings};

/// The replies of the window. Everything else is why it failed.
pub(crate) const SIGNED_IN: &str = "signed_in";
pub(crate) const CODE_REQUIRED: &str = "code_required";
pub(crate) const CODE_REFUSED: &str = "code_refused";

/// The socket in the directory of the state.
pub(crate) const SOCKET: &str = "login.sock";

/// Whether the user lets agents do what `setting` stands for.
pub(crate) fn allowed(env: &impl Fn(&str) -> Option<String>, setting: &str) -> Result<(), Error> {
    let settings = Settings::load(env);
    let settings = settings.map_err(|error| Error::InvalidInput(format!("{error:#}")))?;
    if settings.allows(setting) {
        return Ok(());
    }
    let what = match setting {
        AGENT_BOOKING => "book or cancel",
        AGENT_DOCUMENTS => "read documents",
        _ => "sign in",
    };
    Err(Error::NotEnabled(format!(
        "agents are not allowed to {what}: the user can allow it in a terminal with \
         `doctolib config set {setting} on`"
    )))
}

/// Signs in with the saved email and password, or goes on with a code.
pub(crate) async fn sign_in(
    env: &impl Fn(&str) -> Option<String>,
    code: Option<String>,
) -> Result<SignedIn, Error> {
    allowed(env, AGENT_LOGIN)?;
    if env(doctolib_core::account::ENV_SESSION).is_some_and(|given| !given.is_empty()) {
        let message = "DOCTOLIB_SESSION is set, so a new sign-in would have no effect: the user \
                       has to replace or unset it";
        return Err(Error::InvalidInput(message.to_owned()));
    }
    let code = code.map(|code| code.split_whitespace().collect::<String>());
    let digits = |code: &String| (4..=10).contains(&code.len()) && is_number(code);
    if code.as_ref().is_some_and(|code| !digits(code)) {
        return Err(Error::InvalidInput("the code must be a number".to_owned()));
    }
    let dir = dirs::state().ok_or_else(|| failed("the home directory is unknown"))?;
    let ask = move || exchange(&dir.join(SOCKET), code.as_deref());
    let reply = tokio::task::spawn_blocking(ask).await;
    reply.map_err(|_| failed("the sign-in stopped"))?
}

fn is_number(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn failed(reason: &str) -> Error {
    Error::SignInFailed(reason.to_owned())
}

/// Asks the window for its state, or gives it the code. Opens one if there is
/// none.
fn exchange(socket: &Path, code: Option<&str>) -> Result<SignedIn, Error> {
    let reply = match (talk(socket, code.unwrap_or_default()), code) {
        (Some(reply), _) => reply,
        (None, Some(_)) => {
            return Err(failed(
                "no sign-in is waiting for a code: start again without one",
            ));
        }
        (None, None) => start(socket)?,
    };
    match reply.trim() {
        SIGNED_IN => Ok(SignedIn { signed_in: true }),
        CODE_REQUIRED => Err(Error::CodeRequired { refused: false }),
        CODE_REFUSED => Err(Error::CodeRequired { refused: true }),
        "" => Err(failed("the window does not respond")),
        reason => Err(failed(reason)),
    }
}

/// Sends a line and returns the reply. `None` if nobody listens.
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

/// Starts the process with the window, and returns its first reply.
#[cfg(target_os = "macos")]
fn start(socket: &Path) -> Result<String, Error> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    if !crate::window::possible(&crate::env) {
        return Err(failed("a window cannot open in a remote shell"));
    }
    let program = std::env::current_exe();
    let child = program.and_then(|program| {
        Command::new(program)
            // The account is in Germany, whatever the country of the searches.
            .args(["--country", "de", "login", "--window"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // It has to outlive the command that started it.
            .process_group(0)
            .spawn()
    });
    let mut child = child.map_err(|error| failed(&format!("cannot open a window: {error}")))?;
    for _ in 0..100 {
        if let Some(reply) = talk(socket, "") {
            // Else it stays as a zombie of the MCP server.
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
    Err(failed("the window did not open"))
}

#[cfg(not(target_os = "macos"))]
fn start(_: &Path) -> Result<String, Error> {
    Err(failed(
        "it works on macOS only: the user has to run `doctolib login` in a terminal",
    ))
}
