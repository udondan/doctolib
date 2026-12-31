//! Requests to one service, without cookies unless it is told to keep them.
//!
//! The requests keep the [limits](crate::limit), nothing is retried, and
//! after a refusal nothing is sent for a while. Search terms are not logged.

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
use crate::{Config, Error};

/// A service, like Doctolib.
#[derive(Debug)]
pub(crate) struct Http {
    service: &'static str,
    client: reqwest::Client,
    base: Url,
    limiter: Arc<Limiter>,
}

/// One answer on the way through redirects.
pub(crate) struct Step {
    /// Where the answer leads.
    pub next: Option<Url>,
    /// The names and values of the cookies it sets.
    pub cookies: Vec<(String, String)>,
}

/// The most answers on the way to a file.
const REDIRECTS: usize = 5;

/// The header with the token that requests that change something need.
const CSRF: &str = "x-csrf-token";

/// An answer to a request that belongs to a booking.
pub(crate) struct Reply {
    pub success: bool,
    pub status: StatusCode,
    /// Whether there is no such thing.
    pub missing: bool,
    /// The token for the next request, if it changed.
    pub token: Option<String>,
    pub body: Value,
}

/// The new token in an answer.
fn token(response: &Response) -> Option<String> {
    let token = response.headers().get(CSRF)?;
    Some(token.to_str().ok()?.to_owned())
}

impl Http {
    /// The service at `base_url`, which stores the times of its requests in
    /// `file` below the state directory.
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

    /// The same service in another country, with the same limits.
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

    /// The same service with the same limits, but with the cookies in `jar`.
    pub fn with_cookies(
        &self,
        config: &Config,
        user_agent: &str,
        jar: Arc<Jar>,
    ) -> Result<Self, Error> {
        if !confidential(&self.base) {
            let message = format!("cookies are only sent over HTTPS, not to {}", self.base);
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

    /// Follows one step of a sign-in, which can be a page.
    pub async fn step(&self, url: Url) -> Result<Step, Error> {
        let service = self.service;
        self.limiter.wait().await?;
        let request = self
            .client
            .get(url.clone())
            .header(header::ACCEPT, "text/html");
        let response = request.send().await;
        let response = response.map_err(|e| Error::from_reqwest(service, e))?;
        // Without the query, which has secrets of the sign-in.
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

    /// The token on a page, which requests that change something need.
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

    /// Sends a request once and returns the answer also if it is an error of
    /// the request, which the caller has to understand.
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
                // Some answers have none.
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

    /// Sends a request within the limits, and stops after a refusal.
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
            reason: format!("{status} for {path}"),
        }
    }

    /// Sends `body` as JSON and reads the JSON of the answer.
    pub async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        body: &(impl Serialize + Sync),
    ) -> Result<T, Error> {
        let request = self.client.post(self.url(path)).query(query).json(body);
        self.send(request, path).await
    }

    /// Reads the JSON at `path`.
    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, Error> {
        self.send(self.client.get(self.url(path)).query(query), path)
            .await
    }

    /// Reads a file, which can be on another server. The cookies go only to
    /// this service.
    pub async fn download(&self, mut url: Url) -> Result<Vec<u8>, Error> {
        // The address of the file belongs in no log.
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
            path: path.to_owned(),
            reason: "it leads elsewhere".to_owned(),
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

    /// The address of a page of the service that a link leads to. `None` if
    /// it leads to another site.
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
        // Not even the protocol-level retries reqwest makes by default.
        .retry(reqwest::retry::never());
    match jar {
        Some(jar) => builder.cookie_provider(jar),
        None => builder,
    }
    .build()
}

/// Whether nobody on the way can read the requests: with HTTPS, or on this
/// machine, as in tests.
fn confidential(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    let loopback = address.is_ok_and(|address| address.is_loopback());
    url.scheme() == "https" || loopback
}

/// The trusted roots are part of the binary, so that it also works in a
/// container without any.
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

/// Whether the service refuses requests, by status or as a check for bots.
fn forbidden(response: &Response) -> bool {
    matches!(
        response.status(),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) || response.headers().contains_key("cf-mitigated")
}

/// Whether the service refuses requests, also with a page that wants a
/// browser instead of the JSON.
fn refused(response: &Response) -> bool {
    let kind = response.headers().get(header::CONTENT_TYPE);
    let html = kind.is_some_and(|kind| kind.as_bytes().starts_with(b"text/html"));
    forbidden(response) || (response.status().is_success() && html)
}

/// The time to wait in seconds, if the answer names one.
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
