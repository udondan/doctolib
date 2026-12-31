//! Sign-in window based on macOS's built-in web engine.
//!
//! The window shows Doctolib's own sign-in page. Like a password manager,
//! `window.js` fills in the email, password and code, each only once. Anything
//! else, such as a captcha, is left to the user, who can also do everything by
//! hand. The window closes as soon as it has the cookie that keeps a browser
//! signed in. Nothing is written to disk. The cookies that let Doctolib
//! recognize the device are kept in the keychain.

mod device;
mod exchange;
mod progress;

use std::cell::Cell;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::Context as _;
use doctolib_core::{Account, Client, Config, Credentials, Error, Keychain, Lang, dirs, tr};
use muda::{Menu, PredefinedMenuItem, Submenu};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS as _};
use tao::platform::run_return::EventLoopExtRunReturn as _;
use tao::window::{Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

use crate::{agent, settings, terminal};
use exchange::Exchange;
use progress::Progress;

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";
/// The session cookie, which is set last.
const TOKEN: &str = "_doctolib_idp_access_token";

/// Whether a window can be opened. Not possible in a remote shell.
pub(crate) fn possible(env: &impl Fn(&str) -> Option<String>) -> bool {
    env("SSH_CONNECTION").is_none()
}

/// Creates the menu. Copy and paste shortcuts don't work without one.
fn menu() -> Result<Menu, muda::Error> {
    let edit = tr!(en: "Edit", de: "Bearbeiten", fr: "Édition", it: "Modifica");
    let quit = tr!(en: "Quit", de: "Beenden", fr: "Quitter", it: "Esci");
    let undo = tr!(en: "Undo", de: "Widerrufen", fr: "Annuler", it: "Annulla");
    let cut = tr!(en: "Cut", de: "Ausschneiden", fr: "Couper", it: "Taglia");
    let copy = tr!(en: "Copy", de: "Kopieren", fr: "Copier", it: "Copia");
    let paste = tr!(en: "Paste", de: "Einsetzen", fr: "Coller", it: "Incolla");
    let all = tr!(en: "Select All", de: "Alles auswählen", fr: "Tout sélectionner", it: "Seleziona tutto");
    let app = Submenu::with_items("doctolib", true, &[&PredefinedMenuItem::quit(Some(&quit))])?;
    let edit = Submenu::with_items(
        edit,
        true,
        &[
            &PredefinedMenuItem::undo(Some(&undo)),
            &PredefinedMenuItem::cut(Some(&cut)),
            &PredefinedMenuItem::copy(Some(&copy)),
            &PredefinedMenuItem::paste(Some(&paste)),
            &PredefinedMenuItem::select_all(Some(&all)),
        ],
    )?;
    Menu::with_items(&[&app, &edit])
}

/// Result of a completed sign-in.
struct SignIn {
    /// The cookie that keeps a browser signed in.
    identity: String,
    /// Cookies to restore in the next window.
    device: String,
}

/// Returns the cookies once the sign-in is complete.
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

/// Script that runs on the sign-in page.
const SCRIPT: &str = include_str!("window.js");
/// Events in the window's event loop.
enum Message {
    /// Time to check the page again.
    Tick,
    /// The input the page is asking for, reported by the script.
    Page(String),
    /// Ctrl-C in the terminal.
    Interrupt,
}

fn interrupted() -> String {
    tr!(en: "interrupted", de: "Abgebrochen", fr: "interrompu", it: "interrotto")
}

/// Returns the credentials to use and whether they're new.
async fn credentials(keychain: &Keychain) -> anyhow::Result<Option<(Credentials, bool)>> {
    if let Some(stored) = keychain.credentials()? {
        return Ok(Some((stored, false)));
    }
    let question = tr!(
        en: "Doctolib email (leave empty to sign in manually):",
        de: "E-Mail-Adresse bei Doctolib (leer lassen, um sich im Fenster anzumelden):",
        fr: "Adresse e-mail Doctolib (laissez vide pour vous connecter dans la fenêtre) :",
        it: "Email di Doctolib (lascia vuoto per accedere dalla finestra):",
    );
    let email = terminal::ask(&question).await?;
    let email = email.with_context(interrupted)?.trim().to_owned();
    if email.is_empty() {
        return Ok(None);
    }
    let question = tr!(en: "Password:", de: "Passwort:", fr: "Mot de passe :", it: "Password:");
    let password = terminal::ask_hidden(&question).await?;
    let password = password.with_context(interrupted)?;
    anyhow::ensure!(
        !password.is_empty(),
        tr!(
            en: "the password is empty",
            de: "Das Passwort ist leer",
            fr: "le mot de passe est vide",
            it: "la password è vuota",
        )
    );
    Ok(Some((Credentials::new(email, password), true)))
}

/// Reports a failure without aborting: completing the sign-in matters more
/// than saving data for the next one.
fn noted<T: Default>(result: Result<T, doctolib_core::Error>) -> T {
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        T::default()
    })
}

/// Signs in to the Doctolib site at `base_url` in a window and returns the
/// cookie. Must run on the main thread.
pub(crate) async fn sign_in(base_url: &str, keychain: &Keychain) -> anyhow::Result<String> {
    let with = credentials(keychain).await?;
    let mut progress = Progress::default();
    let lang = Lang::current();
    let known = noted(keychain.device()).unwrap_or_default();
    let with_these = with.as_ref().map(|(with, _)| with);
    let done = open(base_url, &known, with_these, &mut progress, lang);
    if progress.refused && noted(keychain.delete_credentials()) {
        // Otherwise the next sign-in would use the wrong credentials again.
        let text = tr!(
            en: "Removed your saved email and password from the keychain.",
            de: "Ihre gespeicherte E-Mail-Adresse und Ihr Passwort wurden aus dem Schlüsselbund entfernt.",
            fr: "Votre adresse e-mail et votre mot de passe ont été supprimés du trousseau.",
            it: "L'email e la password salvate sono state rimosse dal portachiavi.",
        );
        eprintln!("{text}");
    }
    let SignIn { identity, device } = done?;
    noted(keychain.set_device(&device));
    if let Some((with, true)) = with
        && !progress.refused
    {
        let question = tr!(
            en: "Save your email and password in the keychain? Next time you'll need a code at most. [y/N]",
            de: "E-Mail-Adresse und Passwort im Schlüsselbund speichern? Beim nächsten Mal brauchen Sie dann höchstens einen Code. [j/N]",
            fr: "Enregistrer votre adresse e-mail et votre mot de passe dans le trousseau ? La prochaine fois, il vous faudra tout au plus un code. [o/N]",
            it: "Salvare email e password nel portachiavi? La prossima volta ti servirà al massimo un codice. [s/N]",
        );
        let keep = terminal::ask(&question).await?.unwrap_or_default();
        if terminal::is_yes(&keep) {
            noted(keychain.set_credentials(&with));
        }
    }
    Ok(identity)
}

/// Signs in on behalf of an agent. The window stays hidden unless the user is
/// needed. The agent is kept up to date over a socket.
pub(crate) async fn serve(
    config: &Config,
    keychain: Result<Keychain, Error>,
) -> anyhow::Result<()> {
    // Agents get English messages, but the user may see the window.
    let lang = Lang::current();
    Lang::En.set();
    let dir = dirs::state().context(settings::homeless())?;
    let Some(agent) = Exchange::listen(&dir.join(agent::SOCKET))? else {
        return Ok(());
    };
    let done = sign_in_for(config, keychain, &agent, lang).await;
    let stay = match &done {
        // In case the agent asks again after the user has finished signing in.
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
    lang: Lang,
) -> anyhow::Result<()> {
    let keychain = keychain?;
    let with = keychain.credentials()?.context(
        "no saved email and password: the user has to run `doctolib login` in a terminal and save \
         them",
    )?;
    let mut progress = Progress::for_agent(Arc::clone(agent));
    let known = noted(keychain.device()).unwrap_or_default();
    let done = open(&config.base_url, &known, Some(&with), &mut progress, lang);
    agent.work();
    if progress.refused {
        noted(keychain.delete_credentials());
    }
    let SignIn { identity, device } = done?;
    noted(keychain.set_device(&device));
    Account::login(&Client::new(config)?, config, &keychain, &identity).await?;
    Ok(())
}

/// The web page in the window.
struct Page {
    view: WebView,
    /// URL prefix of Doctolib's sign-in pages.
    sign_in: String,
    host: String,
}

impl Page {
    /// Runs the script, but only on Doctolib's sign-in pages. The script
    /// checks the URL again, because the page may change before it runs.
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

/// Creates the window with its web page and restores the `known` cookies.
fn window(
    base_url: &str,
    known: &str,
    visible: bool,
    events: &EventLoop<Message>,
    lang: Lang,
) -> anyhow::Result<(Window, Page)> {
    let title = lang.within(|| {
        tr!(
            en: "Sign in to Doctolib",
            de: "Bei Doctolib anmelden",
            fr: "Connexion à Doctolib",
            it: "Accedi a Doctolib",
        )
    });
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(520.0, 780.0))
        .with_visible(visible)
        .build(events)
        .with_context(|| {
            tr!(
                en: "can't open a window",
                de: "Das Fenster lässt sich nicht öffnen",
                fr: "impossible d'ouvrir une fenêtre",
                it: "impossibile aprire una finestra",
            )
        })?;
    let sign_in = format!("{base_url}/authn/");
    let (pages, from) = (events.create_proxy(), sign_in.clone());
    let view = WebViewBuilder::new()
        .with_incognito(true)
        .with_ipc_handler(move |request| {
            // Only accept messages from the sign-in page.
            if request.uri().to_string().starts_with(&from) {
                let _ = pages.send_event(Message::Page(request.body().clone()));
            }
        })
        .build(&window)
        .with_context(|| {
            tr!(
                en: "can't open the sign-in page",
                de: "Die Anmeldeseite lässt sich nicht öffnen",
                fr: "impossible d'ouvrir la page de connexion",
                it: "impossibile aprire la pagina di accesso",
            )
        })?;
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

/// Checks what the page is asking for if there's something to fill in, and
/// shows an agent's window if the user is needed.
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
            "Doctolib is asking for something else: the user has to complete the sign-in in the \
             window that just opened, then try again",
        );
    }
}

/// Sends events from outside the window: timer ticks and Ctrl-C.
fn send_ticks(events: &EventLoop<Message>) -> anyhow::Result<()> {
    // Use a separate timer, so that other events can't delay the checks.
    let clock = events.create_proxy();
    thread::spawn(move || {
        while clock.send_event(Message::Tick).is_ok() {
            thread::sleep(Duration::from_millis(500));
        }
    });

    // Earlier prompts took over the signal handler, and the window's event
    // loop blocks their runtime.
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
    lang: Lang,
) -> anyhow::Result<SignIn> {
    let mut events: EventLoop<Message> = EventLoopBuilder::with_user_event().build();
    let visible = progress.agent.is_none();
    events.set_activation_policy(if visible {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    });
    let menu = lang.within(menu).with_context(|| {
        tr!(
            en: "can't create the window's menu",
            de: "Das Menü des Fensters lässt sich nicht erstellen",
            fr: "impossible de créer le menu de la fenêtre",
            it: "impossibile creare il menu della finestra",
        )
    })?;
    menu.init_for_nsapp();
    let (window, page) = window(base_url, known, visible, &events, lang)?;
    eprintln!(
        "{}",
        match with {
            Some(_) => tr!(
                en: "Signing in. If the window asks for anything else, please complete it there.",
                de: "Sie werden angemeldet. Falls das Fenster noch etwas verlangt, erledigen Sie es bitte dort.",
                fr: "Connexion en cours. Si la fenêtre demande autre chose, complétez-la directement.",
                it: "Accesso in corso. Se la finestra richiede altro, completa lì l'operazione.",
            ),
            None => tr!(
                en: "Please sign in to Doctolib in the window. It will close automatically.",
                de: "Bitte melden Sie sich im Fenster bei Doctolib an. Es schließt sich automatisch.",
                fr: "Veuillez vous connecter à Doctolib dans la fenêtre. Elle se fermera automatiquement.",
                it: "Accedi a Doctolib nella finestra. Si chiuderà automaticamente.",
            ),
        }
    );

    send_ticks(&events)?;

    let stopped = Cell::new(false);
    let cookie = Cell::new(None);
    let mut done = false;
    events.run_return(|event, _, next| {
        // Leave the event loop on the next event, so that the window has
        // disappeared by then.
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
                stopped.set(true);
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
    anyhow::ensure!(!stopped.get(), interrupted());
    let cookie = cookie.into_inner();
    if let (None, Some(reason)) = (&cookie, progress.failed()) {
        anyhow::bail!(reason);
    }
    cookie.with_context(|| {
        tr!(
            en: "the window was closed before the sign-in was complete",
            de: "Das Fenster wurde geschlossen, bevor die Anmeldung abgeschlossen war",
            fr: "la fenêtre a été fermée avant la fin de la connexion",
            it: "la finestra è stata chiusa prima di completare l'accesso",
        )
    })
}
