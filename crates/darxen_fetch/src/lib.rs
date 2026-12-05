//! `darxen_fetch`: live NEXRAD Level III products from the NWS
//! Telecommunications Gateway (`tgftp.nws.noaa.gov`), cached on disk.
//!
//! * [`SourceId`] / [`ProductSpec`]: a site and product, and where they live
//!   on the server (`/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/`).
//! * [`listing`]: parsing the server's `sn.0000` … `sn.0250` ring buffers.
//! * [`remote`]: the transport. [`remote::NwsRemote`] (the default) fetches
//!   over HTTPS ([`remote::HttpsRemote`], one kept-alive connection) and
//!   falls back to FTP ([`remote::FtpRemote`], one paced session) when HTTPS
//!   fails or its listing lags; `DARXEN_TRANSPORT=https|ftp` picks one.
//!   [`remote::FakeRemote`] is an in-memory server for tests.
//! * [`DiskCache`]: validated, atomically written frames under
//!   `<root>/level3/<site>/<product>/`.
//! * [`RadarCache`]: the cache in front of a remote: downloads only what is
//!   new, rechecks at most once per interval, falls back to disk offline,
//!   and prunes old frames.
//! * [`RadarMonitor`]: a background thread keeping the newest scans of a
//!   source synced, polling about once per volume scan ([`PollSchedule`]).
//! * [`archive`] and [`replay`]: notable weather events downloaded from the
//!   public archives, and replayed as live ([`remote::ArchiveRemote`],
//!   with a simulated clock).
//! * [`status::SiteStatusSource`]: a radar's outage notices and operating
//!   state, and the network-wide outage index.
//!
//! On `wasm32` only the pure parts build: sources and the catalogue,
//! listings, frame validation and cache file names, and [`PollSchedule`].
//! The transports, [`DiskCache`], [`RadarCache`] and [`RadarMonitor`] need
//! sockets, files and threads, so the browser app does that part itself.
//!
//! ```no_run
//! use darxen_fetch::{CacheConfig, RadarCache, SourceId};
//!
//! let cache = RadarCache::nws(CacheConfig::default());
//! let frame = cache.fetch_latest(&SourceId::new("KTBW", "N0Q")?)?;
//! let bytes = frame.read()?;
//! # Ok::<(), darxen_fetch::FetchError>(())
//! ```

#[cfg(not(target_arch = "wasm32"))]
pub mod archive;
mod cache;
pub mod listing;
mod monitor;
#[cfg(not(target_arch = "wasm32"))]
mod radar_cache;
pub mod remote;
pub mod catalog;
#[cfg(not(target_arch = "wasm32"))]
pub mod replay;
mod source;
pub mod status;
#[cfg(not(target_arch = "wasm32"))]
pub mod warnings;

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::{io, path::PathBuf};

use thiserror::Error;

/// The date-time crate used in this API (`DateTime<Utc>`).
pub use chrono;
pub use cache::{cache_file_name, codes_equivalent, parse_cache_file_name, validate_frame_bytes, CachedFrame};
#[cfg(not(target_arch = "wasm32"))]
pub use cache::{default_cache_dir, DiskCache};
#[cfg(not(target_arch = "wasm32"))]
pub use monitor::RadarMonitor;
pub use monitor::{MonitorConfig, MonitorUpdate, PollSchedule, PollState};
#[cfg(not(target_arch = "wasm32"))]
pub use radar_cache::{AnyRemote, CacheConfig, Clock, RadarCache, SyncReport};
pub use catalog::{ProductChoice, Tilt};
pub use source::{ProductSpec, SourceId, LIVE_URI_SCHEME, RADAR_ROOT, STORM_DIRS};

/// Fetching and caching failures.
#[derive(Debug, Error)]
pub enum FetchError {
    #[error("invalid radar site {0:?}: expected an ICAO id like KTBW (or TBW)")]
    InvalidSite(String),
    #[error("unknown product {0:?}: expected an RPG directory like DS.p94r0 or an alias like N0Q")]
    InvalidProduct(String),
    #[error("invalid live URI {0:?}: expected live://<site>[/<product>], e.g. live://KTBW/P94R0")]
    InvalidUri(String),
    /// The server or the connection to it failed.
    #[error("{op}: {message}")]
    Remote { op: &'static str, message: String },
    /// The server answered, and the file is not there (the ring moved on):
    /// not a transport failure, so no other transport is tried.
    #[error("{op} {file}: no such file")]
    Missing { op: &'static str, file: String },
    /// A downloaded file was not a Level III product for its source.
    #[error("{source_id} {file}: not a usable product: {reason}")]
    InvalidFrame { source_id: String, file: String, reason: String },
    /// The server has no products for this source, and none are cached.
    #[error("no frames available for {0}")]
    NoFrames(String),
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

#[cfg(not(target_arch = "wasm32"))]
impl FetchError {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        FetchError::Io { path: path.to_owned(), source }
    }
}
