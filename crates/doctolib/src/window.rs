//! Sign-in window based on the system's web engine: WebKit on macOS, WebView2 on
//! Windows, WebKitGTK on Linux. Without a screen, the window opens on a virtual
//! one.
//!
//! The window shows Doctolib's own sign-in page. Like a password manager,
//! `window.js` fills in the email, password and code, each only once. Anything
//! else, such as a captcha, is left to the user, who can also do everything by
//! hand. The window closes as soon as it has the cookie that keeps a browser
//! signed in. Nothing is written to disk. The cookies that let Doctolib
//! recognize the device are kept with the session.

#[cfg(windows)]
mod data;
mod device;
mod exchange;
mod page;
mod progress;
#[cfg(target_os = "linux")]
mod screen;

use std::cell::Cell;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::Context as _;
use doctolib_core::{Account, Client, Config, Credentials, Error, Keychain, Lang, dirs, tr};
#[cfg(target_os = "macos")]
use muda::{Menu, PredefinedMenuItem, Submenu};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};
#[cfg(target_os = "macos")]
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS as _};
use tao::platform::run_return::EventLoopExtRunReturn as _;
#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix as _;
use tao::window::{Window, WindowBuilder};
#[cfg(target_os = "linux")]
use wry::WebViewBuilderExtUnix as _;
use wry::{PageLoadEvent, WebView, WebViewBuilder};

use crate::credentials::{self, interrupted, noted};
use crate::{agent, pause, settings, terminal};
use exchange::Exchange;
use page::Page;
#[cfg(target_os = "linux")]
use page::report_refusals;
use progress::Progress;

/// The cookie that keeps a browser signed in.
const IDENTITY: &str = "KEYCLOAK_IDENTITY";
/// The session cookie, which is set last.
const TOKEN: &str = "_doctolib_idp_access_token";

/// Explains why no window can be opened, if so.
pub(crate) fn check(env: &impl Fn(&str) -> Option<String>) -> Result<(), String> {
    #[cfg(not(target_os = "linux"))]
    let problem = env("SSH_CONNECTION").map(|_| {
        tr!(
            en: "can't open a window in a remote shell",
            de: "In einer Remote-Shell lässt sich kein Fenster öffnen",
            fr: "impossible d'ouvrir une fenêtre dans un shell distant",
            it: "impossibile aprire una finestra in una shell remota",
        )
    });
    #[cfg(target_os = "linux")]
    let problem = (screen::needed(env) && !screen::available(env)).then(|| {
        tr!(
            en: "there is no screen, and Xvfb isn't installed",
            de: "Es gibt keinen Bildschirm, und Xvfb ist nicht installiert",
            fr: "il n'y a pas d'écran et Xvfb n'est pas installé",
            it: "non c'è uno schermo e Xvfb non è installato",
        )
    });
    // Windows 10 may lack it.
    #[cfg(windows)]
    let problem = problem.or_else(|| {
        let missing = wry::webview_version().is_err();
        missing.then(|| {
            tr!(
                en: "Microsoft Edge WebView2 isn't installed",
                de: "Microsoft Edge WebView2 ist nicht installiert",
                fr: "Microsoft Edge WebView2 n'est pas installé",
                it: "Microsoft Edge WebView2 non è installato",
            )
        })
    });
    problem.map_or(Ok(()), Err)
}

/// Whether there is no screen, so that nobody would see the window.
#[cfg(target_os = "linux")]
pub(crate) fn screenless(env: &impl Fn(&str) -> Option<String>) -> bool {
    screen::needed(env) || screen::hidden(env)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn screenless(_: &impl Fn(&str) -> Option<String>) -> bool {
    false
}

/// Creates the menu. Copy and paste shortcuts don't work without one.
#[cfg(target_os = "macos")]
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

/// Events in the window's event loop.
enum Message {
    /// Time to check the page again.
    Tick,
    /// The input the page is asking for, reported by the script.
    Page(String),
    /// Doctolib refused a request.
    #[cfg(target_os = "linux")]
    Refused,
    /// Ctrl-C in the terminal.
    Interrupt,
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
    Ok(credentials::ask(&question).await?.map(|with| (with, true)))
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
    // Otherwise the next sign-in would use the wrong credentials again.
    let removed = progress.refused && noted(keychain.delete_credentials());
    let text = tr!(
        en: "Removed your saved email and password from the keychain.\n",
        de: "Ihre gespeicherte E-Mail-Adresse und Ihr Passwort wurden aus dem Schlüsselbund entfernt.\n",
        fr: "Votre adresse e-mail et votre mot de passe ont été supprimés du trousseau.\n",
        it: "L'email e la password salvate sono state rimosse dal portachiavi.\n",
    );
    eprint!("{}", if removed { &*text } else { "" });
    let SignIn { identity, device } = done?;
    noted(keychain.set_device(&device));
    if let Some((with, true)) = with
        && !progress.refused
    {
        credentials::offer_to_save(keychain, &with, terminal::ask).await?;
    }
    Ok(identity)
}

/// Signs in on behalf of another process, with these credentials or the saved
/// ones. The window stays hidden unless the user is needed. The other process
/// is kept up to date over a socket.
pub(crate) async fn serve(
    config: &Config,
    keychain: Result<Keychain, Error>,
    with: Option<Credentials>,
) -> anyhow::Result<()> {
    let env = &crate::env;
    #[cfg(target_os = "linux")]
    let done = if screen::needed(env) {
        Some(screen::run(config.country, with.as_ref()).await)
    } else {
        None
    };
    #[cfg(not(target_os = "linux"))]
    let done = None;
    if let Some(Ok(())) = done {
        return Ok(());
    }
    let hidden = screenless(env);
    let lang = Lang::current();
    if !hidden {
        // Agents get English messages, but the user may see the window.
        Lang::En.set();
    }
    let dir = dirs::state().context(settings::homeless())?;
    let Some(agent) = Exchange::listen(&dir.join(agent::socket(config.country)))? else {
        return Ok(());
    };
    let done = match done {
        Some(failed) => failed,
        None => sign_in_for(config, keychain, with, &agent, lang).await,
    };
    let stay = match &done {
        // In case the agent asks again after the user has finished signing in.
        Ok(()) if !hidden => 30,
        _ => 2,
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
    given: Option<Credentials>,
    agent: &Arc<Exchange>,
    lang: Lang,
) -> anyhow::Result<()> {
    let keychain = keychain?;
    // Read this first, in case the user corrects the files in the meantime.
    let files = keychain.credentials_version();
    let with = match given {
        Some(with) => with,
        None => keychain.credentials()?.with_context(|| {
            tr!(
                en: "no saved email and password: the user has to run `doctolib login` in a terminal and save them",
                de: "Es sind keine Zugangsdaten gespeichert. Der Nutzer muss `doctolib login` in einem Terminal ausführen und sie speichern",
                fr: "aucun identifiant enregistré : l'utilisateur doit lancer `doctolib login` dans un terminal et les enregistrer",
                it: "nessuna credenziale salvata: l'utente deve eseguire `doctolib login` in un terminale e salvarle",
            )
        })?,
    };
    let hidden = screenless(&crate::env);
    let mut progress = Progress::for_agent(Arc::clone(agent), hidden);
    let known = noted(keychain.device()).unwrap_or_default();
    let done = open(&config.base_url, &known, Some(&with), &mut progress, lang);
    agent.work();
    let client = Client::new(config)?;
    if progress.refused {
        noted(keychain.delete_credentials());
    }
    if let Some(reason) = progress.failed().filter(|_| hidden || files.is_some()) {
        match pause::Reason::of(reason) {
            Some(reason) => pause::record(reason, files)?,
            // Doctolib refused a request.
            None => drop(client.refused()),
        }
    }
    let SignIn { identity, device } = done?;
    noted(keychain.set_device(&device));
    Account::login(&client, config, &keychain, &identity).await?;
    pause::clear();
    Ok(())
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
        .with_context(agent::no_window)?;
    let sign_in = format!("{base_url}/authn/");
    let (pages, from) = (events.create_proxy(), sign_in.clone());
    #[cfg(windows)]
    let data = data::Data::new()?;
    #[cfg(windows)]
    let mut context = wry::WebContext::new(Some(data.path().to_owned()));
    #[cfg(windows)]
    let view = WebViewBuilder::new_with_web_context(&mut context);
    #[cfg(not(windows))]
    let view = WebViewBuilder::new();
    let view = view.with_incognito(true).with_ipc_handler(move |request| {
        // Only accept messages from the sign-in page.
        let ours = request.uri().to_string().starts_with(&from);
        let _ = ours.then(|| pages.send_event(Message::Page(request.body().clone())));
    });
    let view = view.with_on_page_load_handler(|event, url| {
        let loaded = matches!(event, PageLoadEvent::Finished);
        tracing::info!(page = page::place(&url), loaded, "page");
    });
    #[cfg(not(target_os = "linux"))]
    let view = view.build(&window).with_context(agent::no_window)?;
    #[cfg(target_os = "linux")]
    let view = view
        .build_gtk(window.default_vbox().with_context(agent::no_window)?)
        .with_context(agent::no_window)?;
    #[cfg(target_os = "linux")]
    report_refusals(&view, base_url, events);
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
        #[cfg(windows)]
        _data: data,
    };
    Ok((window, page))
}

/// Checks what the page is asking for if there's something to fill in, and
/// shows an agent's window if the user is needed.
fn look(window: &Window, page: &Page, progress: &Progress, fills: bool) {
    if fills {
        page.run(None);
    }
    let needed = progress.stuck() && !window.is_visible();
    let Some(agent) = progress.agent.as_ref().filter(|_| needed) else {
        return;
    };
    window.set_visible(true);
    window.set_focus();
    agent.tell(
        "Doctolib is asking for something else: the user has to complete the sign-in in the \
         window that just opened, then try again",
    );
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

/// Creates the menu, and an icon in the Dock if the window is visible.
#[cfg(target_os = "macos")]
fn set_up_app(events: &mut EventLoop<Message>, visible: bool, lang: Lang) -> anyhow::Result<Menu> {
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
    Ok(menu)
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
    // A virtual screen shows it to nobody.
    let visible = progress.agent.is_none() || progress.hidden;
    #[cfg(target_os = "macos")]
    let _menu = set_up_app(&mut events, visible, lang)?;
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
        let closes = |event: &WindowEvent<'_>| matches!(event, WindowEvent::CloseRequested);
        done = matches!(&event, Event::WindowEvent { event, .. } if closes(event));
        match event {
            #[cfg(target_os = "linux")]
            Event::UserEvent(Message::Refused) => {
                progress.stopped = progress.hidden.then_some(agent::BLOCKED);
            }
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
                if progress.slow() {
                    page.describe();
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
    anyhow::ensure!(!stopped.get(), interrupted());
    let cookie = cookie.into_inner();
    if let (None, Some(reason)) = (&cookie, progress.failed()) {
        anyhow::bail!(reason);
    }
    cookie.with_context(closed)
}

fn closed() -> String {
    tr!(
        en: "the window was closed before the sign-in was complete",
        de: "Das Fenster wurde geschlossen, bevor die Anmeldung abgeschlossen war",
        fr: "la fenêtre a été fermée avant la fin de la connexion",
        it: "la finestra è stata chiusa prima di completare l'accesso",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_why_there_is_no_result() {
        for text in [closed, agent::no_window] {
            let all = Lang::ALL.map(|lang| lang.within(text));
            assert!(
                all[0].contains("window") && all[1].to_lowercase().contains("fenster"),
                "{all:?}"
            );
        }
    }
}
