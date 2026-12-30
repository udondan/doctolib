//! The sign-in in a small window, with the web engine of macOS.
//!
//! The user signs in on the page of Doctolib, with a code or a captcha if it
//! asks for one. The window fills nothing in and does not read the form. It
//! waits for the cookie that keeps a browser signed in, and closes. Nothing of
//! it stays on the disk.

use std::cell::Cell;
use std::thread;
use std::time::Duration;

use anyhow::Context as _;
use muda::{Menu, PredefinedMenuItem, Submenu};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS as _};
use tao::platform::run_return::EventLoopExtRunReturn as _;
use tao::window::WindowBuilder;
use wry::{WebView, WebViewBuilder};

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

/// The cookie, once the sign-in is complete.
fn signed_in(page: &WebView) -> Option<String> {
    let cookies = page.cookies().ok()?;
    let value = |name: &str| {
        let cookie = cookies.iter().find(|cookie| cookie.name() == name)?;
        Some(cookie.value().to_owned()).filter(|value| !value.is_empty())
    };
    value(TOKEN)?;
    value(IDENTITY)
}

/// Opens the window and waits until the user signed in to the Doctolib at
/// `base_url`. Returns the cookie. Has to run on the main thread.
pub(crate) fn sign_in(base_url: &str) -> anyhow::Result<String> {
    let mut events: EventLoop<()> = EventLoopBuilder::with_user_event().build();
    events.set_activation_policy(ActivationPolicy::Regular);
    let menu = menu().context("cannot create the menu of the window")?;
    menu.init_for_nsapp();
    let window = WindowBuilder::new()
        .with_title("Sign in to Doctolib")
        .with_inner_size(LogicalSize::new(520.0, 780.0))
        .build(&events)
        .context("cannot open a window")?;
    let page = WebViewBuilder::new()
        .with_url(format!("{base_url}/account/appointments"))
        .with_incognito(true)
        .build(&window)
        .context("cannot open the page to sign in")?;
    window.set_focus();
    eprintln!("Sign in to Doctolib in the window. It closes by itself.");

    // A clock of its own, since other events must not delay the check.
    let clock = events.create_proxy();
    thread::spawn(move || {
        while clock.send_event(()).is_ok() {
            thread::sleep(Duration::from_millis(500));
        }
    });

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
            Event::UserEvent(()) => {
                if let Some(found) = signed_in(&page) {
                    cookie.set(Some(found));
                    done = true;
                }
            }
            _ => {}
        }
        if done {
            window.set_visible(false);
        }
    });
    cookie
        .into_inner()
        .context("the window was closed before the sign-in was complete")
}
