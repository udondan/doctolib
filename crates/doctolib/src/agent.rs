//! Sign-in for agents, which have no terminal to type into.
//!
//! A separate process owns the sign-in window, fills in the saved credentials
//! and listens on a socket. If Doctolib emails a code, the sign-in waits until
//! a second call passes that code along. Only the code travels over the
//! socket, never the password or a cookie.

use std::path::Path;

use doctolib_core::model::SignedIn;
use doctolib_core::{Error, dirs};

use crate::settings::{AGENT_BOOKING, AGENT_DOCUMENTS, AGENT_LOGIN, Settings};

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
        AGENT_BOOKING => "book or cancel appointments",
        AGENT_DOCUMENTS => "access documents",
        _ => "sign in",
    };
    Err(Error::NotEnabled(format!(
        "agents aren't allowed to {what}: the user can enable this in a terminal with `doctolib \
         config set {setting} on`"
    )))
}

/// Signs in with the saved credentials, or continues a sign-in with a code.
pub(crate) async fn sign_in(
    env: &impl Fn(&str) -> Option<String>,
    code: Option<String>,
) -> Result<SignedIn, Error> {
    allowed(env, AGENT_LOGIN)?;
    if env(doctolib_core::account::ENV_SESSION).is_some_and(|given| !given.is_empty()) {
        let message = "signing in has no effect while DOCTOLIB_SESSION is set: the user has to \
                       update or unset it";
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
    reply.map_err(|_| failed("the sign-in process quit unexpectedly"))?
}

fn is_number(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn failed(reason: &str) -> Error {
    Error::SignInFailed(reason.to_owned())
}

/// Asks the window process for its status or passes the code to it. Starts one
/// if none is running.
fn exchange(socket: &Path, code: Option<&str>) -> Result<SignedIn, Error> {
    let reply = match (talk(socket, code.unwrap_or_default()), code) {
        (Some(reply), _) => reply,
        (None, Some(_)) => {
            return Err(failed(
                "no sign-in is waiting for a code: start a new one without a code",
            ));
        }
        (None, None) => start(socket)?,
    };
    match reply.trim() {
        SIGNED_IN => Ok(SignedIn { signed_in: true }),
        CODE_REQUIRED => Err(Error::CodeRequired { refused: false }),
        CODE_REFUSED => Err(Error::CodeRequired { refused: true }),
        "" => Err(failed("the sign-in window isn't responding")),
        reason => Err(failed(reason)),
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
fn start(socket: &Path) -> Result<String, Error> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};

    if !crate::window::possible(&crate::env) {
        return Err(failed("can't open a window in a remote shell"));
    }
    let program = std::env::current_exe();
    let child = program.and_then(|program| {
        Command::new(program)
            // Accounts are always German, regardless of the country being
            // searched.
            .args(["--country", "de", "login", "--window"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // The process has to outlive the command that started it.
            .process_group(0)
            .spawn()
    });
    let mut child = child.map_err(|error| failed(&format!("can't open a window: {error}")))?;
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
    Err(failed("the sign-in window didn't open"))
}

#[cfg(not(target_os = "macos"))]
fn start(_: &Path) -> Result<String, Error> {
    Err(failed(
        "this only works on macOS: the user has to run `doctolib login` in a terminal",
    ))
}
