//! HTTPS transport for `https://tgftp.nws.noaa.gov/`: the same directories
//! as FTP, listed as Apache index pages.
//!
//! * One [`ureq::Agent`] per [`HttpsRemote`] (and one process-wide remote
//!   from [`HttpsRemote::shared`]), so requests reuse its kept-alive
//!   connections: a file costs one GET, not a new data connection.
//! * At most [`HttpsConfig::max_requests`] at once, so a slow one doesn't
//!   hold up the rest. The server's notice (`/readme.txt`, written for FTP)
//!   allows 20 sessions and asks clients not to open many: callers make no
//!   more requests than before, they only stop queueing behind each other.
//! * Redirects are not followed: the server answers a missing file with a
//!   301, which here means [`FetchError::Missing`].
//! * `Accept-Encoding: gzip` (the index shrinks from 30 KB to 3 KB), no
//!   cookies, responses capped at 16 MiB.
//! * Anything that is not a clean answer (a connect, TLS or timeout error,
//!   401, other 4xx, 5xx, or a 200 that is not an index page) is
//!   [`FetchError::Remote`]: the fallback treats it as HTTPS being down.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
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
    /// Gives up after this long without a byte either way. A download that
    /// is still moving, however slowly, goes on: a poor connection must get
    /// its answer in the end, and starting again only makes that later.
    pub stall_timeout: Duration,
    /// Whole request, connect to last byte: only a stop for one that would
    /// trickle for ever.
    pub total_timeout: Duration,
    pub user_agent: String,
    /// Requests, and so connections, at once.
    pub max_requests: usize,
}

impl Default for HttpsConfig {
    /// `https://tgftp.nws.noaa.gov`, 5 s connect, 15 s without a
    /// byte, 10 min in all, `darxen/<version>`, 8 requests at once.
    fn default() -> Self {
        HttpsConfig {
            base_url: "https://tgftp.nws.noaa.gov".to_owned(),
            connect_timeout: Duration::from_secs(5),
            stall_timeout: Duration::from_secs(15),
            total_timeout: Duration::from_secs(10 * 60),
            user_agent: concat!("darxen/", env!("CARGO_PKG_VERSION")).to_owned(),
            max_requests: 8,
        }
    }
}

/// An HTTPS client for the NWS server. Clones share the agent, its
/// connections and the limit on requests at once.
#[derive(Clone)]
pub struct HttpsRemote {
    inner: Arc<Inner>,
}

struct Inner {
    config: HttpsConfig,
    state: Mutex<State>,
    /// Signalled when a request ends.
    ended: Condvar,
}

struct State {
    agent: Agent,
    in_flight: usize,
}

/// A request under way, counted until dropped.
struct InFlight<'a>(&'a Inner);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.state().in_flight -= 1;
        self.0.ended.notify_one();
    }
}

fn agent(config: &HttpsConfig) -> Agent {
    Config::builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .https_only(config.base_url.starts_with("https://"))
        .timeout_resolve(Some(config.stall_timeout))
        .timeout_connect(Some(config.connect_timeout))
        .timeout_per_read(Some(config.stall_timeout))
        .timeout_per_write(Some(config.stall_timeout))
        .timeout_global(Some(config.total_timeout))
        .user_agent(config.user_agent.as_str())
        .max_idle_connections(config.max_requests)
        .max_idle_connections_per_host(config.max_requests)
        .build()
        .into()
}

impl HttpsRemote {
    pub fn new(config: HttpsConfig) -> Self {
        let agent = agent(&config);
        let state = Mutex::new(State { agent, in_flight: 0 });
        HttpsRemote { inner: Arc::new(Inner { config, state, ended: Condvar::new() }) }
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
        self.inner.config.clone()
    }

    /// Drops the pooled connections (the next request reconnects). Requests
    /// under way finish on theirs.
    pub fn disconnect(&self) {
        self.inner.state().agent = agent(&self.inner.config);
    }
}

/// What a GET came back with.
enum Got {
    Body(Vec<u8>),
    /// A status other than 200.
    Status(u16),
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for its turn, then the agent to make one request with.
    fn begin(&self) -> (Agent, InFlight<'_>) {
        let limit = self.config.max_requests.max(1);
        let mut state = self.ended.wait_while(self.state(), |s| s.in_flight >= limit).unwrap_or_else(PoisonError::into_inner);
        state.in_flight += 1;
        (state.agent.clone(), InFlight(self))
    }

    fn get(&self, path: &str) -> Result<Got, FetchError> {
        let (agent, _in_flight) = self.begin();
        let url = format!("{}{path}", self.config.base_url);
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{url}: {message}") };
        let mut span = darxen_perf::span("net", "GET").with("via", "https");
        span.arg("url", &url);
        let result = agent.get(&url).call();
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
        got
    }
}

impl RadarRemote for HttpsRemote {
    fn list(&mut self, source: &SourceId, _now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let dir = source.remote_dir();
        match self.inner.get(&dir)? {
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
        match self.inner.get(&path)? {
            Got::Body(bytes) => Ok(bytes),
            // A missing file answers 301 (to the directory).
            Got::Status(301 | 302 | 404) => Err(FetchError::Missing { op: "GET", file: path }),
            Got::Status(status) => Err(FetchError::Remote { op: "GET", message: format!("{path}: HTTP {status}") }),
        }
    }

    fn list_sites(&mut self, product: &ProductSpec, _now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        let dir = product.remote_dir();
        match self.inner.get(&dir)? {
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

    fn max_requests(&self) -> usize {
        self.inner.config.max_requests.max(1)
    }

    /// Same as [`HttpsRemote::disconnect`].
    fn release(&mut self) {
        self.disconnect();
    }

    fn transport(&self, _source: &SourceId) -> Option<Via> {
        Some(Via { transport: Transport::Https, fallback: false })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::mpsc,
        thread,
    };

    use super::*;

    /// Whether slow answers may go, and its signal.
    type Gate = Arc<(Mutex<bool>, Condvar)>;

    /// A server that holds every request for `/slow/…` until `release`d and
    /// answers the others at once.
    fn server() -> (String, mpsc::Receiver<()>, Gate) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (arrived_tx, arrived) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let gate = Arc::clone(&release);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (gate, arrived) = (Arc::clone(&gate), arrived_tx.clone());
                thread::spawn(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let first = lines.next().unwrap().unwrap();
                    while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
                    if first.contains("/slow/") {
                        let _ = arrived.send(());
                        let open = gate.0.lock().unwrap();
                        drop(gate.1.wait_while(open, |open| !*open).unwrap());
                    }
                    let mut stream = stream;
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
                });
            }
        });
        (base, arrived, release)
    }

    /// A server that sends `body` a byte at a time, `gap` apart, after
    /// promising `length` bytes, then holds the connection open.
    fn trickle(body: &'static [u8], length: usize, gap: Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n").unwrap();
            for byte in body {
                thread::sleep(gap);
                stream.write_all(&[*byte]).unwrap();
            }
            let _ = lines.next(); // until the client hangs up
        });
        base
    }

    #[test]
    fn a_download_that_keeps_moving_outlasts_the_stall_timeout() {
        let remote = |base_url| {
            HttpsRemote::new(HttpsConfig { base_url, stall_timeout: Duration::from_millis(400), ..HttpsConfig::default() })
        };
        let slow = remote(trickle(b"0123456789", 10, Duration::from_millis(80)));
        let started = std::time::Instant::now();
        assert!(matches!(slow.inner.get("/f"), Ok(Got::Body(b)) if b == b"0123456789"));
        assert!(started.elapsed() > Duration::from_millis(400), "{:?}", started.elapsed());

        let stalled = remote(trickle(b"0123", 10, Duration::from_millis(1)));
        let error = stalled.inner.get("/f").err().expect("no byte for the stall timeout").to_string();
        assert!(error.contains("timeout"), "{error}");
    }

    #[test]
    fn a_slow_request_holds_up_no_other_until_the_limit() {
        let (base_url, arrived, release) = server();
        let remote = HttpsRemote::new(HttpsConfig { base_url, max_requests: 2, ..HttpsConfig::default() });
        let slow = |remote: &HttpsRemote| {
            let remote = remote.clone();
            thread::spawn(move || matches!(remote.inner.get("/slow/"), Ok(Got::Body(_))))
        };
        let first = slow(&remote);
        arrived.recv().unwrap();
        assert!(matches!(remote.inner.get("/quick/"), Ok(Got::Body(b)) if b == b"ok"), "beside the slow one");

        let second = slow(&remote);
        arrived.recv().unwrap();
        let (tx, third) = mpsc::channel();
        let waiting = remote.clone();
        thread::spawn(move || tx.send(waiting.inner.get("/quick/").is_ok()));
        assert!(third.recv_timeout(Duration::from_millis(100)).is_err(), "two are out: the third waits");
        *release.0.lock().unwrap() = true;
        release.1.notify_all();
        assert!(third.recv().unwrap() && first.join().unwrap() && second.join().unwrap());
        assert_eq!(remote.inner.state().in_flight, 0);
    }
}
