//! HTTP requests to one service. Cookies are off unless enabled explicitly.
//!
//! Requests respect the [rate limits](crate::limit) and are never retried.
//! After a refusal, nothing is sent for a while. Search terms are not logged.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::cookie::Jar;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url};
use rustls::{ClientConfig, RootCertStore};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::limit::{Limiter, Limits};
use crate::{Config, Error, tr};

/// A remote service such as Doctolib.
#[derive(Debug, Clone)]
pub(crate) struct Http {
    service: &'static str,
    client: reqwest::Client,
    base: Url,
    limiter: Arc<Limiter>,
}

/// A single response in a redirect chain.
pub(crate) struct Step {
    /// Redirect target.
    pub next: Option<Url>,
    /// Names and values of the cookies being set.
    pub cookies: Vec<(String, String)>,
}

/// Maximum number of responses when following redirects to a file.
const REDIRECTS: usize = 5;

/// CSRF header required by requests that change something.
const CSRF: &str = "x-csrf-token";

/// Response to a request that is part of a booking.
pub(crate) struct Reply {
    pub success: bool,
    pub status: StatusCode,
    /// Whether the resource doesn't exist.
    pub missing: bool,
    /// CSRF token for the next request, if it changed.
    pub token: Option<String>,
    pub body: Value,
}

/// Reads a new CSRF token from a response.
fn token(response: &Response) -> Option<String> {
    let token = response.headers().get(CSRF)?;
    Some(token.to_str().ok()?.to_owned())
}

impl Http {
    /// Connects to the service at `base_url`. Request timestamps are stored in
    /// `file` in the state directory.
    pub fn new(
        config: &Config,
        base_url: &str,
        user_agent: &str,
        limits: Limits,
        file: &str,
    ) -> Result<Self, Error> {
        let file = config.state_dir.as_ref().map(|dir| dir.join(file));
        let limiter = Arc::new(Limiter::new(limits, file));
        Self::build(config, base_url, user_agent, limits.service, limiter)
    }

    /// The same service in another country, sharing the rate limits.
    pub fn with(&self, config: &Config, base_url: &str, user_agent: &str) -> Result<Self, Error> {
        let limiter = Arc::clone(&self.limiter);
        Self::build(config, base_url, user_agent, self.service, limiter)
    }

    fn build(
        config: &Config,
        base_url: &str,
        user_agent: &str,
        service: &'static str,
        limiter: Arc<Limiter>,
    ) -> Result<Self, Error> {
        let base =
            Url::parse(base_url).map_err(|e| Error::InvalidInput(format!("{base_url}: {e}")))?;
        let client = client(config, user_agent, None);
        Ok(Self {
            service,
            client: client.map_err(|e| Error::from_reqwest(service, e))?,
            base,
            limiter,
        })
    }

    /// The limiter for all requests to this service.
    pub fn limiter(&self) -> &Limiter {
        &self.limiter
    }

    /// The same service and rate limits, using the cookies in `jar`.
    pub fn with_cookies(
        &self,
        config: &Config,
        user_agent: &str,
        jar: Arc<Jar>,
    ) -> Result<Self, Error> {
        if !confidential(&self.base) {
            let base = &self.base;
            let message = tr!(
                en: "refusing to send cookies to {base} without HTTPS",
                de: "Cookies werden nicht ohne HTTPS an {base} gesendet",
                fr: "les cookies ne sont pas envoyés à {base} sans HTTPS",
                it: "i cookie non vengono inviati a {base} senza HTTPS",
            );
            return Err(Error::InvalidInput(message));
        }
        let client = client(config, user_agent, Some(jar));
        Ok(Self {
            service: self.service,
            client: client.map_err(|e| Error::from_reqwest(self.service, e))?,
            base: self.base.clone(),
            limiter: Arc::clone(&self.limiter),
        })
    }

    /// Performs one step of the sign-in redirect chain. The response may be a
    /// page.
    pub async fn step(&self, url: Url) -> Result<Step, Error> {
        let service = self.service;
        self.limiter.wait().await?;
        let request = self
            .client
            .get(url.clone())
            .header(header::ACCEPT, "text/html");
        let response = request.send().await;
        let response = response.map_err(|e| Error::from_reqwest(service, e))?;
        // Log the path only: the query contains sign-in secrets.
        tracing::info!(service, path = url.path(), status = %response.status(), "response");
        if forbidden(&response) {
            return Err(self.limiter.block(retry_after(&response)));
        }
        let status = response.status();
        if !status.is_success() && !status.is_redirection() {
            return Err(Error::Unavailable {
                service,
                reason: format!("{status} for {}", url.path()),
            });
        }
        let next = response.headers().get(header::LOCATION);
        let next = next.and_then(|next| url.join(next.to_str().ok()?).ok());
        let cookies = response.headers().get_all(header::SET_COOKIE).iter();
        let cookies = cookies.filter_map(|cookie| {
            let (name, rest) = cookie.to_str().ok()?.split_once('=')?;
            let value = rest.split(';').next()?;
            Some((name.trim().to_owned(), value.trim().to_owned()))
        });
        Ok(Step {
            next,
            cookies: cookies.collect(),
        })
    }

    /// Reads the CSRF token from a page.
    pub async fn token(&self, path: &str) -> Result<Option<String>, Error> {
        let page = self.client.get(self.url(path));
        let response = self.answer(page.header(header::ACCEPT, "text/html"), path);
        let response = response.await?;
        if let Some(token) = token(&response) {
            return Ok(Some(token));
        }
        let page = response.text().await;
        let page = page.map_err(|e| Error::from_reqwest(self.service, e))?;
        let mut tags = page.split('<');
        let tag = tags.find(|tag| tag.starts_with("meta") && tag.contains("\"csrf-token\""));
        let value = tag.and_then(|tag| tag.split_once("content=\"")?.1.split_once('"'));
        Ok(value.map(|(token, _)| token.replace("&#43;", "+").replace("&amp;", "&")))
    }

    /// Sends a request once. Client errors are returned as a reply for the
    /// caller to interpret.
    pub async fn exchange(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        csrf: Option<&str>,
        body: Option<&Value>,
    ) -> Result<Reply, Error> {
        let reads = method == Method::GET;
        let mut request = self.client.request(method, self.url(path)).query(query);
        if let Some(csrf) = csrf {
            request = request.header(CSRF, csrf);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = self.answer(request, path).await?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(Error::LoginRequired);
        }
        if status.is_server_error() || status.is_redirection() {
            return Err(self.unavailable(status, path));
        }
        let token = token(&response);
        let body = response.bytes().await;
        let body = body.map_err(|e| Error::from_reqwest(self.service, e))?;
        Ok(Reply {
            success: status.is_success(),
            status,
            missing: status == StatusCode::NOT_FOUND,
            token,
            body: match serde_json::from_slice(&body) {
                Ok(body) => body,
                // Some responses have no body.
                Err(_) if !reads || body.is_empty() || !status.is_success() => Value::Null,
                Err(error) => {
                    return Err(Error::UnexpectedAnswer {
                        path: path.to_owned(),
                        reason: error.to_string(),
                    });
                }
            },
        })
    }

    /// Sends a request within the rate limits and blocks further ones if
    /// refused.
    async fn answer(&self, request: RequestBuilder, path: &str) -> Result<Response, Error> {
        let service = self.service;
        self.limiter.wait().await?;
        let response = request.send().await;
        let response = response.map_err(|e| Error::from_reqwest(service, e))?;
        tracing::info!(service, path, status = %response.status(), "response");
        if forbidden(&response) {
            return Err(self.limiter.block(retry_after(&response)));
        }
        Ok(response)
    }

    fn unavailable(&self, status: StatusCode, path: &str) -> Error {
        Error::Unavailable {
            service: self.service,
            reason: tr!(
                en: "{status} for {path}",
                de: "{status} für {path}",
                fr: "{status} pour {path}",
                it: "{status} per {path}",
            ),
        }
    }

    /// Posts `body` as JSON and parses the JSON response.
    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        body: &(impl Serialize + Sync),
    ) -> Result<T, Error> {
        let request = self.client.post(self.url(path)).query(query).json(body);
        self.send(request, path).await
    }

    /// Fetches and parses the JSON at `path`.
    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, Error> {
        self.send(self.client.get(self.url(path)).query(query), path)
            .await
    }

    /// Downloads a file, following redirects to other servers if necessary.
    /// Cookies are only sent to this service.
    pub async fn download(&self, mut url: Url) -> Result<Vec<u8>, Error> {
        // Keep the file's URL out of the logs.
        let path = "a file";
        for _ in 0..REDIRECTS {
            if !confidential(&url) {
                break;
            }
            let request = self.client.get(url.clone()).header(header::ACCEPT, "*/*");
            let response = self.answer(request, path).await?;
            let status = response.status();
            if status.is_redirection() {
                let next = response.headers().get(header::LOCATION);
                let next = next.and_then(|next| url.join(next.to_str().ok()?).ok());
                url = next.ok_or_else(|| self.unavailable(status, path))?;
                continue;
            }
            if status == StatusCode::UNAUTHORIZED {
                return Err(Error::LoginRequired);
            }
            if !status.is_success() {
                return Err(self.unavailable(status, path));
            }
            let content = response.bytes().await;
            let content = content.map_err(|e| Error::from_reqwest(self.service, e))?;
            return Ok(content.to_vec());
        }
        Err(Error::UnexpectedAnswer {
            path: tr!(
                en: "a file",
                de: "einer Datei",
                fr: "un fichier",
                it: "un file",
            ),
            reason: tr!(
                en: "too many redirects, or no secure connection",
                de: "zu viele Weiterleitungen oder keine sichere Verbindung",
                fr: "trop de redirections, ou connexion non sécurisée",
                it: "troppi reindirizzamenti o connessione non sicura",
            ),
        })
    }

    pub fn url(&self, path: &str) -> Url {
        let mut url = self.base.clone();
        url.set_path(path);
        url
    }

    async fn send<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        path: &str,
    ) -> Result<T, Error> {
        let service = self.service;
        let response = self.answer(request, path).await?;
        let status = response.status();
        if refused(&response) {
            return Err(self.limiter.block(retry_after(&response)));
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(Error::LoginRequired);
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound(path.to_owned()));
        }
        if status == StatusCode::GONE {
            return Err(Error::Gone(path.to_owned()));
        }
        if !status.is_success() {
            return Err(self.unavailable(status, path));
        }
        let body = response.bytes().await;
        let body = body.map_err(|e| Error::from_reqwest(service, e))?;
        serde_json::from_slice(&body).map_err(|error| Error::UnexpectedAnswer {
            path: path.to_owned(),
            reason: error.to_string(),
        })
    }

    /// Resolves a link to a page on this service. Returns `None` if it points
    /// to another site.
    pub fn page(&self, link: &str) -> Option<Url> {
        let url = self.base.join(link).ok()?;
        (url.origin() == self.base.origin()).then_some(url)
    }
}

fn client(
    config: &Config,
    user_agent: &str,
    jar: Option<Arc<Jar>>,
) -> reqwest::Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert(
        header::ACCEPT_LANGUAGE,
        HeaderValue::from_static(config.country.accept_language()),
    );
    let builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls())
        .user_agent(user_agent)
        .default_headers(headers)
        .timeout(config.timeout)
        .redirect(reqwest::redirect::Policy::none())
        // Also disable reqwest's default protocol-level retries.
        .retry(reqwest::retry::never());
    match jar {
        Some(jar) => builder.cookie_provider(jar),
        None => builder,
    }
    .build()
}

/// Whether the connection is safe from eavesdropping: HTTPS, or a loopback
/// address as used in tests.
fn confidential(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    let loopback = address.is_ok_and(|address| address.is_loopback());
    url.scheme() == "https" || loopback
}

/// Root certificates are bundled, so this also works in containers that don't
/// have any.
fn tls() -> ClientConfig {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("aws-lc-rs supports the default protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

/// Whether the service refused the request, either by status code or with a
/// bot check.
fn forbidden(response: &Response) -> bool {
    matches!(
        response.status(),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) || response.headers().contains_key("cf-mitigated")
}

/// Like [`forbidden`], but also treats an HTML page in place of JSON as a
/// refusal.
fn refused(response: &Response) -> bool {
    let kind = response.headers().get(header::CONTENT_TYPE);
    let html = kind.is_some_and(|kind| kind.as_bytes().starts_with(b"text/html"));
    forbidden(response) || (response.status().is_success() && html)
}

/// Seconds to wait, if the response specifies them.
fn retry_after(response: &Response) -> Option<Duration> {
    let value = response.headers().get(header::RETRY_AFTER)?;
    let seconds = value.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_cookies_confidential() {
        for (url, expected) in [
            ("https://www.doctolib.de", true),
            ("http://127.0.0.1:8080", true),
            ("http://[::1]:8080", true),
            ("http://www.doctolib.de", false),
            ("http://192.168.0.1", false),
        ] {
            assert_eq!(confidential(&Url::parse(url).unwrap()), expected, "{url}");
        }
    }
}
