//! FTP transport for `tgftp.nws.noaa.gov`, with NWS etiquette built in.
//!
//! * One connection per [`FtpRemote`] (and one process-wide remote from
//!   [`FtpRemote::shared`]); every operation holds its lock, so concurrent
//!   callers queue instead of opening parallel connections.
//! * The connection stays open between operations and is reopened once
//!   when the server has dropped it while idle.
//! * Transfers (`LIST` and `RETR`) are spaced at least
//!   [`FtpConfig::min_transfer_interval`] apart.
//! * Connect, read and write timeouts on both the control and data sockets.

use std::{
    io::Read,
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use suppaftp::{types::FileType, FtpError, FtpStream};

use super::{RadarRemote, Transport, Via};
use crate::{
    listing::{seq_file_name, RingListing, SiteDir},
    FetchError, ProductSpec, SourceId,
};

/// Largest file accepted from the server. Level III products are tens to
/// hundreds of kB; this only guards memory against a misbehaving server.
const MAX_FILE_BYTES: u64 = 16 << 20;

/// How to reach the server and how gently to use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// TCP connect timeout, control and data connections.
    pub connect_timeout: Duration,
    /// Read/write timeout on established sockets.
    pub io_timeout: Duration,
    /// Minimum time from the end of one transfer to the start of the next.
    pub min_transfer_interval: Duration,
}

impl Default for FtpConfig {
    /// `tgftp.nws.noaa.gov:21`, anonymous, 15 s timeouts, 250 ms spacing.
    fn default() -> Self {
        FtpConfig {
            host: "tgftp.nws.noaa.gov".to_owned(),
            port: 21,
            user: "anonymous".to_owned(),
            password: "darxen@darxen.org".to_owned(),
            connect_timeout: Duration::from_secs(15),
            io_timeout: Duration::from_secs(15),
            min_transfer_interval: Duration::from_millis(250),
        }
    }
}

/// A serialised, paced FTP connection. Clones share the connection.
#[derive(Clone)]
pub struct FtpRemote {
    session: Arc<Mutex<Session>>,
}

struct Session {
    config: FtpConfig,
    stream: Option<FtpStream>,
    last_transfer: Option<Instant>,
}

impl FtpRemote {
    pub fn new(config: FtpConfig) -> Self {
        FtpRemote { session: Arc::new(Mutex::new(Session { config, stream: None, last_transfer: None })) }
    }

    /// The process-wide connection to `tgftp.nws.noaa.gov` with the default
    /// [`FtpConfig`]. Everything in the process that uses it shares one
    /// connection and one pace.
    pub fn shared() -> Self {
        static SHARED: OnceLock<FtpRemote> = OnceLock::new();
        SHARED.get_or_init(|| FtpRemote::new(FtpConfig::default())).clone()
    }

    pub fn config(&self) -> FtpConfig {
        self.lock().config.clone()
    }

    /// `LIST` of an absolute server directory, as raw lines, e.g. the
    /// `SI.*` site directories under a product directory.
    pub fn list_dir(&self, dir: &str) -> Result<Vec<String>, FetchError> {
        let _span = darxen_perf::span("net", "LIST").with("via", "ftp").with("url", dir);
        self.lock().transfer("LIST", |stream| stream.list(Some(dir)))
    }

    /// Closes the connection (it reopens on the next request).
    pub fn disconnect(&self) {
        self.lock().close();
    }

    fn lock(&self) -> MutexGuard<'_, Session> {
        // A panic mid-operation may leave the control channel mid-reply.
        self.session.lock().unwrap_or_else(|poisoned| {
            let mut session = poisoned.into_inner();
            session.stream = None;
            session
        })
    }
}

impl Session {
    /// Runs one transfer on the open connection, opening it if needed. If a
    /// reused connection turns out to be dead, reconnects and retries once.
    fn transfer<T>(
        &mut self,
        op: &'static str,
        mut run: impl FnMut(&mut FtpStream) -> Result<T, FtpError>,
    ) -> Result<T, FetchError> {
        self.pace();
        let reused = self.stream.is_some();
        let result = self.run_once(op, &mut run);
        let result = match result {
            Err(Failure::Connection(_)) if reused => {
                self.pace();
                self.run_once(op, &mut run)
            }
            other => other,
        };
        self.last_transfer = Some(Instant::now());
        result.map_err(|f| match f {
            Failure::Connection(e) | Failure::Permanent(e) => e,
        })
    }

    fn run_once<T>(
        &mut self,
        op: &'static str,
        run: &mut impl FnMut(&mut FtpStream) -> Result<T, FtpError>,
    ) -> Result<T, Failure> {
        if self.stream.is_none() {
            self.stream = Some(self.connect().map_err(Failure::Connection)?);
        }
        let stream = self.stream.as_mut().expect("connected above");
        match run(stream) {
            Ok(value) => Ok(value),
            Err(e) => {
                let code = match &e {
                    FtpError::UnexpectedResponse(r) => Some(r.status.code()),
                    _ => None,
                };
                let permanent = code.is_some_and(|c| (500..600).contains(&c));
                let error = if op == "RETR" && code == Some(550) {
                    // The caller names the file.
                    FetchError::Missing { op, file: String::new() }
                } else {
                    FetchError::Remote { op, message: e.to_string() }
                };
                if permanent {
                    // e.g. 550 no such file: the session is still fine.
                    Err(Failure::Permanent(error))
                } else {
                    // Timeouts, resets, 421 closing, 425/426 data connection
                    // trouble: the control channel cannot be trusted.
                    self.close();
                    Err(Failure::Connection(error))
                }
            }
        }
    }

    fn connect(&self) -> Result<FtpStream, FetchError> {
        let config = &self.config;
        let failed = |message: String| FetchError::Remote { op: "connect", message };
        let addrs: Vec<SocketAddr> = (config.host.as_str(), config.port)
            .to_socket_addrs()
            .map_err(|e| failed(format!("resolving {}: {e}", config.host)))?
            .collect();
        let (connect_timeout, io_timeout) = (config.connect_timeout, config.io_timeout);
        let open = move |addr: SocketAddr| -> std::io::Result<TcpStream> {
            let socket = TcpStream::connect_timeout(&addr, connect_timeout)?;
            socket.set_read_timeout(Some(io_timeout))?;
            socket.set_write_timeout(Some(io_timeout))?;
            Ok(socket)
        };
        let mut last_error = None;
        let socket = addrs.iter().find_map(|&addr| open(addr).map_err(|e| last_error = Some(e)).ok()).ok_or_else(|| {
            failed(match last_error {
                Some(e) => format!("{}:{}: {e}", config.host, config.port),
                None => format!("{} has no addresses", config.host),
            })
        })?;

        let mut stream = FtpStream::connect_with_stream(socket)
            .map_err(|e| failed(e.to_string()))?
            .passive_stream_builder(move |addr| open(addr).map_err(FtpError::ConnectionError));
        stream.login(config.user.as_str(), config.password.as_str()).map_err(|e| failed(format!("login: {e}")))?;
        stream.transfer_type(FileType::Binary).map_err(|e| failed(format!("TYPE I: {e}")))?;
        Ok(stream)
    }

    fn pace(&self) {
        if let Some(last) = self.last_transfer {
            let ready = last + self.config.min_transfer_interval;
            let now = Instant::now();
            if ready > now {
                thread::sleep(ready - now);
            }
        }
    }

    fn close(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            let _ = stream.quit();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

enum Failure {
    /// The connection is gone or unusable; a reconnect may help.
    Connection(FetchError),
    /// The server answered with a permanent error.
    Permanent(FetchError),
}

impl RadarRemote for FtpRemote {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let dir = source.remote_dir();
        let _span = darxen_perf::span("net", "LIST").with("via", "ftp").with("url", &dir);
        let lines = self.lock().transfer("LIST", |stream| stream.list(Some(&dir)))?;
        Ok(RingListing::from_ftp_lines(&lines, now))
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let path = format!("{}{}", source.remote_dir(), seq_file_name(seq));
        let mut span = darxen_perf::span("net", "RETR").with("via", "ftp").with("url", &path);
        let bytes = self
            .lock()
            .transfer("RETR", |stream| {
                stream.retr(&path, |reader| {
                    let mut bytes = Vec::new();
                    reader.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).map_err(FtpError::ConnectionError)?;
                    Ok(bytes)
                })
            })
            .map_err(|e| match e {
                FetchError::Missing { op, .. } => FetchError::Missing { op, file: path.clone() },
                other => other,
            })?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(FetchError::Remote { op: "RETR", message: format!("{path} is over {MAX_FILE_BYTES} bytes") });
        }
        span.arg("bytes", bytes.len());
        Ok(bytes)
    }

    fn list_sites(&mut self, product: &ProductSpec, now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        let lines = self.list_dir(&product.remote_dir())?;
        Ok(SiteDir::from_ftp_lines(&lines, now))
    }

    /// Same as [`FtpRemote::disconnect`].
    fn release(&mut self) {
        self.disconnect();
    }

    fn transport(&self, _source: &SourceId) -> Option<Via> {
        Some(Via { transport: Transport::Ftp, fallback: false })
    }
}

