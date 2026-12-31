//! A local server that stands in for Doctolib and Nominatim.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::response::Response;
use doctolib_core::{Client, Config, Country};

type Received = Arc<Mutex<Vec<(Parts, String)>>>;

/// The server and the requests it received.
pub struct Server {
    pub config: Config,
    pub requests: Received,
}

impl Server {
    /// Starts a server that computes its response from the request and its
    /// body.
    pub async fn start(
        answer: impl Fn(&Parts, &str) -> Response + Clone + Send + Sync + 'static,
    ) -> Self {
        let requests = Received::default();
        let handler = move |State(requests): State<Received>, request: Request| async move {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let body = String::from_utf8(body.to_vec()).unwrap();
            let response = answer(&parts, &body);
            requests.lock().unwrap().push((parts, body));
            response
        };
        let app = Router::new()
            .fallback(handler)
            .with_state(Arc::clone(&requests));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mut config = Config::new(Country::Germany, &|_| Some(url.clone()));
        config.state_dir = None;
        config.limits.interval = Duration::ZERO;
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { config, requests }
    }

    pub fn client(&self) -> Client {
        Client::new(&self.config).unwrap()
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}
