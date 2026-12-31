//! Doctolib's sign-in page in the window.

#[cfg(target_os = "linux")]
use tao::event_loop::EventLoop;
#[cfg(target_os = "linux")]
use webkit2gtk::{URIResponseExt as _, WebResourceExt as _, WebViewExt as _};
use wry::WebView;
#[cfg(target_os = "linux")]
use wry::WebViewExtUnix as _;

#[cfg(target_os = "linux")]
use super::Message;
use super::{IDENTITY, TOKEN};

/// Script that runs on the sign-in page.
const SCRIPT: &str = include_str!("../window.js");

/// Describes the sign-in page for the log: kinds of fields and labels of
/// buttons, but never what the fields contain.
const DESCRIBE: &str = r#"(() => {
  const seen = (all) => [...document.querySelectorAll(all)].filter((e) => e.offsetParent !== null);
  const off = (e) => (e.disabled ? " (disabled)" : "");
  return JSON.stringify({
    fields: seen("input").map((e) => (e.autocomplete || e.type) + (e.value ? " (filled in)" : "") + off(e)),
    buttons: seen("button").map((e) => e.textContent.trim().slice(0, 40) + off(e)),
    frames: document.querySelectorAll("iframe").length,
  });
})()"#;

/// A URL for the log. Its query may contain secrets.
pub(super) fn place(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or_default()
}

/// The web page in the window.
pub(super) struct Page {
    pub(super) view: WebView,
    /// URL prefix of Doctolib's sign-in pages.
    pub(super) sign_in: String,
    pub(super) host: String,
    /// Deleted after the view has closed.
    #[cfg(windows)]
    pub(super) _data: super::data::Data,
}

impl Page {
    /// Logs what the window shows, because the sign-in doesn't get on.
    pub(super) fn describe(&self) {
        let url = self.view.url().unwrap_or_default();
        let cookies = self.view.cookies().unwrap_or_default();
        let has = |name| cookies.iter().any(|cookie| cookie.name() == name);
        let (token, identity) = (has(TOKEN), has(IDENTITY));
        tracing::info!(page = place(&url), token, identity, "waiting");
        // Other pages may show personal data.
        let ours = url.starts_with(&self.sign_in);
        let script = if ours { DESCRIBE } else { "" };
        let log = |form: String| tracing::info!(form, "waiting");
        let _ = self.view.evaluate_script_with_callback(script, log);
    }

    /// Runs the script, but only on Doctolib's sign-in pages. The script
    /// checks the URL again, because the page may change before it runs.
    pub(super) fn run(&self, step: Option<(&str, String)>) {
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

/// Reports when Doctolib refuses a request for signing in, or wants to check
/// the browser first.
#[cfg(target_os = "linux")]
pub(super) fn report_refusals(view: &WebView, base_url: &str, events: &EventLoop<Message>) {
    let ours = ["/auth", "/account"].map(|path| format!("{base_url}{path}"));
    let events = events.create_proxy();
    view.webview()
        .connect_resource_load_started(move |_, resource, _| {
            let (ours, events) = (ours.clone(), events.clone());
            resource.connect_finished(move |resource| {
                let status = resource.response().map(|response| response.status_code());
                let url = resource.uri().unwrap_or_default();
                // Leave out images that are part of the page.
                let url_shown = Some(place(&url)).filter(|url| url.starts_with("http"));
                tracing::debug!(status, url = url_shown, "response");
                if matches!(status, Some(403 | 429))
                    && ours.iter().any(|ours| url.starts_with(ours))
                {
                    let _ = events.send_event(Message::Refused);
                }
            });
        });
}
