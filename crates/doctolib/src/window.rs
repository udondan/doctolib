//! The sign-in in a small window, with the web engine of macOS.
//!
//! The page is the one of Doctolib. `window.js` fills in the email, the
//! password and the code there, each once, like a password manager. Whatever
//! else the page asks for, like a captcha, is left to the user, who can also
//! do all of it. The window waits for the cookie that keeps a browser signed
//! in, and closes. Nothing of it stays on the disk. The keychain keeps the
//! cookies by which Doctolib recognizes a device.

mod device;

use std::cell::Cell;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use doctolib_core::{Credentials, Keychain};
use muda::{Menu, PredefinedMenuItem, Submenu};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS as _};
use tao::platform::run_return::EventLoopExtRunReturn as _;
use tao::window::{Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

use crate::terminal;

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";
/// The cookie of a session, which comes last.
const TOKEN: &str = "_doctolib_idp_access_token";

/// Whether a window can open: not in a remote shell.
pub(crate) fn possible(env: &impl Fn(&str) -> Option<String>) -> bool {
    env("SSH_CONNECTION").is_none()
}

/// The menu, without which the shortcuts to copy and paste do nothing.
fn menu() -> Result<Menu, muda::Error> {
    let app = Submenu::with_items("doctolib", true, &[&PredefinedMenuItem::quit(None)])?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ],
    )?;
    Menu::with_items(&[&app, &edit])
}

/// What a complete sign-in leaves.
struct SignIn {
    /// The cookie that keeps a browser signed in.
    identity: String,
    /// The cookies for the next window.
    device: String,
}

/// The cookies, once the sign-in is complete.
fn signed_in(page: &WebView, host: &str) -> Option<SignIn> {
    let cookies = page.cookies().ok()?;
    let value = |name: &str| {
        let cookie = cookies.iter().find(|cookie| cookie.name() == name)?;
        Some(cookie.value().to_owned()).filter(|value| !value.is_empty())
    };
    value(TOKEN)?;
    Some(SignIn {
        identity: value(IDENTITY)?,
        device: device::keep(&cookies, host),
    })
}

/// The script for the page to sign in.
const SCRIPT: &str = include_str!("window.js");
/// How long the page can take to answer to a code.
const PATIENCE: Duration = Duration::from_secs(8);
/// The most codes to ask for, so that nobody gets locked out.
const CODES: usize = 3;

/// What happens in the window.
enum Message {
    /// Time to look at the page again.
    Tick,
    /// What the page asks for, from the script.
    Page(String),
    /// Ctrl-C in the terminal.
    Interrupt,
}

/// What was filled in so far.
#[derive(Default)]
struct Progress {
    /// The steps that are done, each once.
    steps: Vec<&'static str>,
    /// When the last code was sent, and how many were.
    code: Option<Instant>,
    codes: usize,
    asked: bool,
    /// Whether Doctolib refused the email or the password.
    refused: bool,
}

impl Progress {
    /// The step to do now with its text, if there is one.
    fn next(&mut self, page: &str, with: &Credentials) -> Option<(&'static str, String)> {
        let (page, refused) = match page.strip_suffix(" refused") {
            Some(page) => (page, true),
            None => (page, false),
        };
        match page {
            "choice" => self.once("choice", String::new),
            "username" if !refused => self.once("username", || with.email.clone()),
            "password" if !refused => self.once("password", || with.password().to_owned()),
            "username" | "password" if !self.refused => {
                self.refused = true;
                eprintln!(
                    "Doctolib rejected the email or password. Please continue in the window."
                );
                None
            }
            "code" => self.code(),
            _ => None,
        }
    }

    fn once(
        &mut self,
        step: &'static str,
        text: impl Fn() -> String,
    ) -> Option<(&'static str, String)> {
        let new = !self.steps.contains(&step);
        new.then(|| {
            self.steps.push(step);
            (step, text())
        })
    }

    /// Asks for a code in the terminal, without waiting for it: the user can
    /// also type it into the window.
    fn code(&mut self) -> Option<(&'static str, String)> {
        let waiting = self.code.is_some_and(|sent| sent.elapsed() < PATIENCE);
        if waiting || self.codes >= CODES {
            return None;
        }
        if !self.asked {
            self.asked = true;
            if self.codes > 0 {
                eprintln!("That code was not accepted.");
            }
            eprint!("Enter the code Doctolib just sent you: ");
            // Lines from before the question are no codes.
            while terminal::line().is_some() {}
        }
        let code: String = terminal::line()?.split_whitespace().collect();
        self.asked = false;
        if code.is_empty() {
            return None;
        }
        self.code = Some(Instant::now());
        self.codes += 1;
        Some(("code", code))
    }
}

/// The email and password to use, and whether they are new.
async fn credentials(keychain: &Keychain) -> anyhow::Result<Option<(Credentials, bool)>> {
    if let Some(stored) = keychain.credentials()? {
        return Ok(Some((stored, false)));
    }
    let question = "Doctolib email (leave empty to sign in manually):";
    let email = terminal::ask(question).await?;
    let email = email.context("interrupted")?.trim().to_owned();
    if email.is_empty() {
        return Ok(None);
    }
    let password = terminal::ask_hidden("Password:").await?;
    let password = password.context("interrupted")?;
    anyhow::ensure!(!password.is_empty(), "the password is empty");
    Ok(Some((Credentials::new(email, password), true)))
}

/// Says what failed, and goes on: a complete sign-in is worth more than what
/// the keychain keeps for the next one.
fn noted<T: Default>(result: Result<T, doctolib_core::Error>) -> T {
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        T::default()
    })
}

/// Signs in to the Doctolib at `base_url` in a window. Returns the cookie.
/// Has to run on the main thread.
pub(crate) async fn sign_in(base_url: &str, keychain: &Keychain) -> anyhow::Result<String> {
    let with = credentials(keychain).await?;
    let mut progress = Progress::default();
    let known = noted(keychain.device()).unwrap_or_default();
    let with_these = with.as_ref().map(|(with, _)| with);
    let done = open(base_url, &known, with_these, &mut progress);
    if progress.refused && noted(keychain.delete_credentials()) {
        // Else the next sign-in would send the wrong ones again.
        eprintln!("Removed the saved email and password from the keychain.");
    }
    let SignIn { identity, device } = done?;
    noted(keychain.set_device(&device));
    if let Some((with, true)) = with
        && !progress.refused
    {
        let question = "Save your email and password in the keychain? Next time you will need \
                        at most a code. [y/N]";
        let keep = terminal::ask(question).await?.unwrap_or_default();
        if terminal::is_yes(&keep) {
            noted(keychain.set_credentials(&with));
        }
    }
    Ok(identity)
}

/// The page in the window.
struct Page {
    view: WebView,
    /// The start of the address where Doctolib signs users in.
    sign_in: String,
    host: String,
}

impl Page {
    /// Runs the script, but only where Doctolib signs users in. The script
    /// looks again, since the page can change until it runs.
    fn run(&self, step: Option<(&str, String)>) {
        let there = |url: String| url.starts_with(&self.sign_in);
        if self.view.url().is_ok_and(there) {
            let there = serde_json::Value::from(&*self.sign_in);
            let step = step.map_or(String::new(), |(step, text)| {
                format!(", \"{step}\", {}", serde_json::Value::from(text))
            });
            let script = format!("{}({there}{step})", SCRIPT.trim_end());
            let _ = self.view.evaluate_script(&script);
        }
    }
}

/// The window with the page, which gets the `known` cookies.
fn window(
    base_url: &str,
    known: &str,
    events: &EventLoop<Message>,
) -> anyhow::Result<(Window, Page)> {
    let window = WindowBuilder::new()
        .with_title("Sign in to Doctolib")
        .with_inner_size(LogicalSize::new(520.0, 780.0))
        .build(events)
        .context("cannot open a window")?;
    let sign_in = format!("{base_url}/authn/");
    let (pages, from) = (events.create_proxy(), sign_in.clone());
    let view = WebViewBuilder::new()
        .with_incognito(true)
        .with_ipc_handler(move |request| {
            // Only what the page to sign in says.
            if request.uri().to_string().starts_with(&from) {
                let _ = pages.send_event(Message::Page(request.body().clone()));
            }
        })
        .build(&window)
        .context("cannot open the page to sign in")?;
    let host = base_url.parse::<wry::http::Uri>()?;
    let host = host.host().unwrap_or_default().to_owned();
    for cookie in device::restore(known, &host) {
        view.set_cookie(&cookie)?;
    }
    view.load_url(&format!("{base_url}/account/appointments"))?;
    window.set_focus();
    let page = Page {
        view,
        sign_in,
        host,
    };
    Ok((window, page))
}

/// Sends what does not come from the window: the ticks and Ctrl-C.
fn send_ticks(events: &EventLoop<Message>) -> anyhow::Result<()> {
    // A clock of its own, since other events must not delay the check.
    let clock = events.create_proxy();
    thread::spawn(move || {
        while clock.send_event(Message::Tick).is_ok() {
            thread::sleep(Duration::from_millis(500));
        }
    });

    // The questions before took over the signal, and the loop of the window
    // blocks their runtime.
    let signals = events.create_proxy();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    thread::spawn(move || {
        if runtime.block_on(tokio::signal::ctrl_c()).is_ok() {
            let _ = signals.send_event(Message::Interrupt);
        }
    });
    Ok(())
}

/// Opens the window and waits until the user is signed in.
fn open(
    base_url: &str,
    known: &str,
    with: Option<&Credentials>,
    progress: &mut Progress,
) -> anyhow::Result<SignIn> {
    let mut events: EventLoop<Message> = EventLoopBuilder::with_user_event().build();
    events.set_activation_policy(ActivationPolicy::Regular);
    let menu = menu().context("cannot create the menu of the window")?;
    menu.init_for_nsapp();
    let (window, page) = window(base_url, known, &events)?;
    eprintln!(
        "{}",
        match with {
            Some(_) =>
                "Signing in. If the window asks for anything else, please complete it there.",
            None => "Please sign in to Doctolib in the window. It will close automatically.",
        }
    );

    send_ticks(&events)?;

    let interrupted = Cell::new(false);
    let cookie = Cell::new(None);
    let mut done = false;
    events.run_return(|event, _, next| {
        // The next event after the end leaves the loop, so that the window
        // has disappeared by then.
        *next = if done {
            ControlFlow::Exit
        } else {
            ControlFlow::Wait
        };
        if done {
            return;
        }
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => done = true,
            Event::UserEvent(Message::Interrupt) => {
                interrupted.set(true);
                eprintln!();
                done = true;
            }
            Event::UserEvent(Message::Tick) => {
                let found = signed_in(&page.view, &page.host);
                done = found.is_some();
                cookie.set(found);
                if with.is_some() {
                    page.run(None);
                }
            }
            Event::UserEvent(Message::Page(asks)) => {
                if let Some(step) = with.and_then(|with| progress.next(&asks, with)) {
                    page.run(Some(step));
                }
            }
            _ => {}
        }
        if done {
            window.set_visible(false);
        }
    });
    anyhow::ensure!(!interrupted.get(), "interrupted");
    cookie
        .into_inner()
        .context("the window was closed before the sign-in was complete")
}
