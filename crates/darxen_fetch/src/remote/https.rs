//! HTTPS transport for `https://tgftp.nws.noaa.gov/`: the same directories
//! as FTP, listed as Apache index pages.
//!
//! * One [`ureq::Agent`] per [`HttpsRemote`] (and one process-wide remote
//!   from [`HttpsRemote::shared`]), so requests reuse one kept-alive
//!   connection: a file costs one GET, not a new data connection.
//! * Redirects are not followed: the server answers a missing file with a
//!   301, which here means [`FetchError::Missing`].
//! * `Accept-Encoding: gzip` (the index shrinks from 30 KB to 3 KB), no
//!   cookies, responses capped at 16 MiB.
//! * Anything that is not a clean answer (a connect, TLS or timeout error,
//!   401, other 4xx, 5xx, or a 200 that is not an index page) is
//!   [`FetchError::Remote`]: the fallback treats it as HTTPS being down.

use std::{
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use ureq::{config::Config, Agent};

use super::{RadarRemote, Transport, Via};
use crate::{
    listing::{seq_file_name, RingListing, SiteDir},
    FetchError, ProductSpec, SourceId,
};

/// Largest response accepted (as for FTP).
const MAX_BODY_BYTES: u64 = 16 << 20;

/// Where the HTTPS server is and how to talk to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsConfig {
    /// Scheme and host, no trailing slash: `https://tgftp.nws.noaa.gov`.
    pub base_url: String,
    /// Short, so that a dead endpoint falls back to FTP quickly.
    pub connect_timeout: Duration,
    /// Whole request, connect to last byte.
    pub timeout: Duration,
    pub user_agent: String,
    /// Minimum time from the end of one request to the start of the next.
    pub min_request_interval: Duration,
}

impl Default for HttpsConfig {
    /// `https://tgftp.nws.noaa.gov`, 5 s connect, 15 s per request,
    /// `darxen/<version>`, no spacing (requests are serialised already).
    fn default() -> Self {
        HttpsConfig {
            base_url: "https://tgftp.nws.noaa.gov".to_owned(),
            connect_timeout: Duration::from_secs(5),
            timeout: Duration::from_secs(15),
            user_agent: concat!("darxen/", env!("CARGO_PKG_VERSION")).to_owned(),
            min_request_interval: Duration::ZERO,
        }
    }
}

/// A serialised HTTPS client for the NWS server. Clones share the agent and
/// its connection.
#[derive(Clone)]
pub struct HttpsRemote {
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    config: HttpsConfig,
    agent: Agent,
    last_request: Option<Instant>,
}

fn agent(config: &HttpsConfig) -> Agent {
    Config::builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .https_only(config.base_url.starts_with("https://"))
        .timeout_connect(Some(config.connect_timeout))
        .timeout_global(Some(config.timeout))
        .user_agent(config.user_agent.as_str())
        .max_idle_connections(1)
        .max_idle_connections_per_host(1)
        .build()
        .into()
}

impl HttpsRemote {
    pub fn new(config: HttpsConfig) -> Self {
        let agent = agent(&config);
        HttpsRemote { inner: Arc::new(Mutex::new(Inner { config, agent, last_request: None })) }
    }

    /// The process-wide client with the default [`HttpsConfig`], or
    /// `DARXEN_HTTPS_BASE` as its base URL when set.
    pub fn shared() -> Self {
        static SHARED: OnceLock<HttpsRemote> = OnceLock::new();
        SHARED
            .get_or_init(|| {
                let mut config = HttpsConfig::default();
                if let Ok(base) = std::env::var("DARXEN_HTTPS_BASE")
                    && !base.trim().is_empty()
                {
                    config.base_url = base.trim().trim_end_matches('/').to_owned();
                }
                HttpsRemote::new(config)
            })
            .clone()
    }

    pub fn config(&self) -> HttpsConfig {
        self.lock().config.clone()
    }

    /// Drops the pooled connection (the next request reconnects).
    pub fn disconnect(&self) {
        let mut inner = self.lock();
        inner.agent = agent(&inner.config);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a GET came back with.
enum Got {
    Body(Vec<u8>),
    /// A status other than 200.
    Status(u16),
}

impl Inner {
    fn get(&mut self, path: &str) -> Result<Got, FetchError> {
        if let Some(last) = self.last_request {
            let ready = last + self.config.min_request_interval;
            let now = Instant::now();
            if ready > now {
                thread::sleep(ready - now);
            }
        }
        let url = format!("{}{path}", self.config.base_url);
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{url}: {message}") };
        let mut span = darxen_perf::span("net", "GET").with("via", "https");
        span.arg("url", &url);
        let result = self.agent.get(&url).call();
        let got = match result {
            Ok(mut response) => {
                let status = response.status().as_u16();
                if status == 200 {
                    response
                        .body_mut()
                        .with_config()
                        .limit(MAX_BODY_BYTES)
                        .read_to_vec()
                        .map(Got::Body)
                        .map_err(|e| failed(e.to_string()))
                } else {
                    Ok(Got::Status(status))
                }
            }
            Err(e) => Err(failed(e.to_string())),
        };
        if span.recording() {
            match &got {
                Ok(Got::Body(body)) => span.arg("bytes", body.len()),
                Ok(Got::Status(status)) => span.arg("status", status),
                Err(e) => span.arg("error", e),
            }
        }
        drop(span);
        self.last_request = Some(Instant::now());
        got
    }
}

impl RadarRemote for HttpsRemote {
    fn list(&mut self, source: &SourceId, _now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let dir = source.remote_dir();
        match self.lock().get(&dir)? {
            Got::Body(body) => {
                RingListing::from_index_html(&String::from_utf8_lossy(&body)).ok_or_else(|| FetchError::Remote {
                    op: "GET",
                    message: format!("{dir}: the server did not answer with a directory index"),
                })
            }
            // No such directory: the site does not carry the product, as an
            // empty FTP listing says.
            Got::Status(403 | 404) => Ok(RingListing::default()),
            Got::Status(status) => Err(FetchError::Remote { op: "GET", message: format!("{dir}: HTTP {status}") }),
        }
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let path = format!("{}{}", source.remote_dir(), seq_file_name(seq));
        match self.lock().get(&path)? {
            Got::Body(bytes) => Ok(bytes),
            // A missing file answers 301 (to the directory).
            Got::Status(301 | 302 | 404) => Err(FetchError::Missing { op: "GET", file: path }),
            Got::Status(status) => Err(FetchError::Remote { op: "GET", message: format!("{path}: HTTP {status}") }),
        }
    }

    fn list_sites(&mut self, product: &ProductSpec, _now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        let dir = product.remote_dir();
        match self.lock().get(&dir)? {
            Got::Body(body) => {
                SiteDir::from_index_html(&String::from_utf8_lossy(&body)).ok_or_else(|| FetchError::Remote {
                    op: "GET",
                    message: format!("{dir}: the server did not answer with a directory index"),
                })
            }
            Got::Status(403 | 404) => Ok(Vec::new()),
            Got::Status(status) => Err(FetchError::Remote { op: "GET", message: format!("{dir}: HTTP {status}") }),
        }
    }

    /// Same as [`HttpsRemote::disconnect`].
    fn release(&mut self) {
        self.disconnect();
    }

    fn transport(&self, _source: &SourceId) -> Option<Via> {
        Some(Via { transport: Transport::Https, fallback: false })
    }
}
