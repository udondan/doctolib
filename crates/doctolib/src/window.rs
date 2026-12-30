//! The sign-in in a small window, with the web engine of macOS.
//!
//! The page is the one of Doctolib. `window.js` fills in the email, the
//! password and the code there, each once, like a password manager. Whatever
//! else the page asks for, like a captcha, is left to the user, who can also
//! do all of it. The window waits for the cookie that keeps a browser signed
//! in, and closes. Nothing of it stays on the disk. The keychain keeps the
//! cookies by which Doctolib recognizes a device.

mod device;
mod exchange;
mod progress;

use std::cell::Cell;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::Context as _;
use doctolib_core::{Account, Client, Config, Credentials, Error, Keychain, dirs};
use muda::{Menu, PredefinedMenuItem, Submenu};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS as _};
use tao::platform::run_return::EventLoopExtRunReturn as _;
use tao::window::{Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

use crate::{agent, terminal};
use exchange::Exchange;
use progress::Progress;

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
/// What happens in the window.
enum Message {
    /// Time to look at the page again.
    Tick,
    /// What the page asks for, from the script.
    Page(String),
    /// Ctrl-C in the terminal.
    Interrupt,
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

/// Signs in for an agent, in a window that nobody sees unless it needs the
/// user, and tells it over a socket what happens.
pub(crate) async fn serve(
    config: &Config,
    keychain: Result<Keychain, Error>,
) -> anyhow::Result<()> {
    let dir = dirs::state().context("the home directory is unknown")?;
    let Some(agent) = Exchange::listen(&dir.join(agent::SOCKET))? else {
        return Ok(());
    };
    let done = sign_in_for(config, keychain, &agent).await;
    let stay = match &done {
        // For an agent that asks again after the user completed it.
        Ok(()) => 30,
        Err(_) => 2,
    };
    agent.tell(&done.map_or_else(
        |error| format!("{error:#}"),
        |()| agent::SIGNED_IN.to_owned(),
    ));
    thread::sleep(Duration::from_secs(stay));
    agent.end();
    Ok(())
}

async fn sign_in_for(
    config: &Config,
    keychain: Result<Keychain, Error>,
    agent: &Arc<Exchange>,
) -> anyhow::Result<()> {
    let keychain = keychain?;
    let with = keychain.credentials()?.context(
        "no email and password are saved: the user has to run `doctolib login` in a terminal \
         and save them",
    )?;
    let mut progress = Progress::for_agent(Arc::clone(agent));
    let known = noted(keychain.device()).unwrap_or_default();
    let done = open(&config.base_url, &known, Some(&with), &mut progress);
    agent.work();
    if progress.refused {
        noted(keychain.delete_credentials());
    }
    let SignIn { identity, device } = done?;
    noted(keychain.set_device(&device));
    Account::login(&Client::new(config)?, config, &keychain, &identity).await?;
    Ok(())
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
    visible: bool,
    events: &EventLoop<Message>,
) -> anyhow::Result<(Window, Page)> {
    let window = WindowBuilder::new()
        .with_title("Sign in to Doctolib")
        .with_inner_size(LogicalSize::new(520.0, 780.0))
        .with_visible(visible)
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
    if visible {
        window.set_focus();
    }
    let page = Page {
        view,
        sign_in,
        host,
    };
    Ok((window, page))
}

/// Looks what the page wants, if there is something to fill in, and shows the
/// window of an agent if it needs the user.
fn look(window: &Window, page: &Page, progress: &Progress, fills: bool) {
    if fills {
        page.run(None);
    }
    if !progress.stuck() || window.is_visible() {
        return;
    }
    window.set_visible(true);
    window.set_focus();
    if let Some(agent) = &progress.agent {
        agent.tell(
            "Doctolib asks for something else: the user has to complete the sign-in in the \
             window that just opened, then try again",
        );
    }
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
    let visible = progress.agent.is_none();
    events.set_activation_policy(if visible {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    });
    let menu = menu().context("cannot create the menu of the window")?;
    menu.init_for_nsapp();
    let (window, page) = window(base_url, known, visible, &events)?;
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
                done = found.is_some() || progress.failed().is_some();
                cookie.set(found);
                look(&window, &page, progress, with.is_some());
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
    let cookie = cookie.into_inner();
    if let (None, Some(reason)) = (&cookie, progress.failed()) {
        anyhow::bail!(reason);
    }
    cookie.context("the window was closed before the sign-in was complete")
}
