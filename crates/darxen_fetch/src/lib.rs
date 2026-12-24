//! `darxen_fetch`: live NEXRAD Level III products from the NWS
//! Telecommunications Gateway (`tgftp.nws.noaa.gov`), cached on disk.
//!
//! * [`SourceId`] / [`ProductSpec`]: a site and product, and where they live
//!   on the server (`/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/`).
//! * [`listing`]: parsing the server's `sn.0000` … `sn.0250` ring buffers.
//! * [`remote`]: the transport. [`remote::NwsRemote`] (the default) fetches
//!   over HTTPS ([`remote::HttpsRemote`], a few kept-alive connections) and
//!   falls back to FTP ([`remote::FtpRemote`], one paced session) when HTTPS
//!   fails or its listing lags; `DARXEN_TRANSPORT=https|ftp` picks one.
//!   Super resolution comes from the AWS bucket instead
//!   ([`remote::AwsLevel3Remote`], routed by [`RadarCache::routed`]).
//! * [`s3`]: that bucket's listings and key names.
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
#[cfg(not(target_arch = "wasm32"))]
mod lane;
pub mod level2;
pub mod listing;
mod monitor;
#[cfg(not(target_arch = "wasm32"))]
mod radar_cache;
pub mod remote;
pub mod s3;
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
pub use cache::{codes_equivalent, validate_frame_bytes, CacheFileName, CachedFrame};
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

impl FetchError {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        FetchError::Io { path: path.to_owned(), source }
    }

    /// What sort of failure this is, for a message in plain words.
    pub fn kind(&self) -> FetchErrorKind {
        match self {
            FetchError::Remote { .. } => FetchErrorKind::Unreachable,
            FetchError::Missing { .. } => FetchErrorKind::Missing,
            FetchError::InvalidFrame { .. } => FetchErrorKind::BadData,
            FetchError::NoFrames(_) => FetchErrorKind::NoFrames,
            FetchError::Io { .. } => FetchErrorKind::Storage,
            FetchError::InvalidSite(_) | FetchError::InvalidProduct(_) | FetchError::InvalidUri(_) => {
                FetchErrorKind::Invalid
            }
        }
    }
}

/// A [`FetchError`] sorted for the user: what went wrong, not where.
///
/// Ordered from least to most serious, so the worst of several is their
/// [`Iterator::max`]. A storage failure is the worst (nothing can be kept),
/// then an unreachable server (it explains everything else that failed),
/// then unreadable data; a file gone from the ring is routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FetchErrorKind {
    /// The source itself is wrong: a bad site, product or URI.
    Invalid,
    /// The server has no files for this source.
    NoFrames,
    /// A listed file was gone when fetched (the ring moved on).
    Missing,
    /// A downloaded file was not a usable product.
    BadData,
    /// The server, or the connection to it, failed.
    Unreachable,
    /// The cache on this device could not be read or written.
    Storage,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_has_a_kind() {
        use FetchErrorKind::*;
        let cases = [
            (FetchError::InvalidSite("X".into()), Invalid),
            (FetchError::InvalidProduct("X".into()), Invalid),
            (FetchError::InvalidUri("X".into()), Invalid),
            (FetchError::Remote { op: "LIST", message: "timed out".into() }, Unreachable),
            (FetchError::Missing { op: "RETR", file: "sn.0001".into() }, Missing),
            (FetchError::InvalidFrame { source_id: "KTBW".into(), file: "f".into(), reason: "r".into() }, BadData),
            (FetchError::NoFrames("KTBW".into()), NoFrames),
            (FetchError::Io { path: PathBuf::from("/c"), source: io::Error::other("full") }, Storage),
        ];
        for (error, kind) in cases {
            assert_eq!(error.kind(), kind, "{error}");
        }
    }
}
