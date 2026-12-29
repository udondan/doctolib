//! Requests to one service, without cookies.
//!
//! The requests keep the [limits](crate::limit), nothing is retried, and
//! after a refusal nothing is sent for a while. Search terms are not logged.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{RequestBuilder, Response, StatusCode, Url};
use rustls::{ClientConfig, RootCertStore};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::limit::{Limiter, Limits};
use crate::{Config, Error};

/// A service, like Doctolib.
#[derive(Debug)]
pub(crate) struct Http {
    service: &'static str,
    client: reqwest::Client,
    base: Url,
    limiter: Limiter,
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
        let service = limits.service;
        let base =
            Url::parse(base_url).map_err(|e| Error::InvalidInput(format!("{base_url}: {e}")))?;
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        headers.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static(config.country.accept_language()),
        );
        let client = reqwest::Client::builder()
            .tls_backend_preconfigured(tls())
            .user_agent(user_agent)
            .default_headers(headers)
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            // Not even the protocol-level retries reqwest makes by default.
            .retry(reqwest::retry::never())
            .build();
        let client = client.map_err(|e| Error::from_reqwest(service, e))?;
        let file = config.state_dir.as_ref().map(|dir| dir.join(file));
        Ok(Self {
            service,
            client,
            base,
            limiter: Limiter::new(limits, file),
        })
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

    fn url(&self, path: &str) -> Url {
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
        self.limiter.wait().await?;
        let response = request
            .send()
            .await
            .map_err(|e| Error::from_reqwest(service, e))?;
        let status = response.status();
        tracing::info!(service, path, %status, "response");
        if refused(&response) {
            return Err(self.limiter.block(retry_after(&response)));
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound(path.to_owned()));
        }
        if status == StatusCode::GONE {
            return Err(Error::Gone(path.to_owned()));
        }
        if !status.is_success() {
            return Err(Error::Unavailable {
                service,
                reason: format!("{status} for {path}"),
            });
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

/// Whether the service refuses requests: by status, or with a page that wants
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
