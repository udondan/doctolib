//! The HTTP client of Doctolib, without a login and without cookies.
//!
//! The requests look like those of a desktop browser. They keep the
//! [limits](crate::limit), nothing is retried, and after a refusal nothing
//! is sent for a while. Search terms are not logged.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode, Url};
use rustls::{ClientConfig, RootCertStore};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::limit::Limiter;
use crate::{Config, Error};

/// The `User-Agent` of a desktop browser.
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";

/// The file with the times of the requests to Doctolib.
const REQUESTS: &str = "requests.json";

/// Reads Doctolib.
#[derive(Debug)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    limiter: Limiter,
}

impl Client {
    pub fn new(config: &Config) -> Result<Self, Error> {
        let base = Url::parse(&config.base_url)
            .map_err(|e| Error::InvalidInput(format!("{}: {e}", config.base_url)))?;
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        headers.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static(config.country.accept_language()),
        );
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls())
            .user_agent(USER_AGENT)
            .default_headers(headers)
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            // Not even the protocol-level retries reqwest makes by default.
            .retry(reqwest::retry::never())
            .build()
            .map_err(Error::from_reqwest)?;
        let file = config.state_dir.as_ref().map(|dir| dir.join(REQUESTS));
        Ok(Self {
            http,
            base,
            limiter: Limiter::new(config.limits, file),
        })
    }

    /// Sends `body` as JSON and reads the JSON of the answer.
    pub(crate) async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &(impl Serialize + Sync),
    ) -> Result<T, Error> {
        let mut url = self.base.clone();
        url.set_path(path);
        self.send(self.http.post(url).json(body), path).await
    }

    async fn send<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        path: &str,
    ) -> Result<T, Error> {
        self.limiter.wait().await?;
        let response = request.send().await.map_err(Error::from_reqwest)?;
        let status = response.status();
        tracing::debug!(path, %status, "response");
        if refused(&response) {
            return Err(self.limiter.block(retry_after(&response)));
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound(path.to_owned()));
        }
        if !status.is_success() {
            return Err(Error::Unavailable(format!("{status} for {path}")));
        }
        let body = response.bytes().await.map_err(Error::from_reqwest)?;
        serde_json::from_slice(&body).map_err(|error| Error::UnexpectedAnswer {
            path: path.to_owned(),
            reason: error.to_string(),
        })
    }

    /// The address of a page that a link from Doctolib leads to. `None` if
    /// it leads to another site.
    pub(crate) fn page(&self, link: &str) -> Option<String> {
        let url = self.base.join(link).ok()?;
        (url.origin() == self.base.origin()).then(|| url.into())
    }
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

/// Whether Doctolib refuses requests: by status, or with a page that wants
/// a browser instead of the JSON.
fn refused(response: &Response) -> bool {
    let html = || {
        let kind = response.headers().get(header::CONTENT_TYPE);
        kind.is_some_and(|kind| kind.as_bytes().starts_with(b"text/html"))
    };
    let status = response.status();
    matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) || response.headers().contains_key("cf-mitigated")
        || (status.is_success() && html())
}

/// The time to wait in seconds, if the answer names one.
fn retry_after(response: &Response) -> Option<Duration> {
    let value = response.headers().get(header::RETRY_AFTER)?;
    let seconds = value.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}
