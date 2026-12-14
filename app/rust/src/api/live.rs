//! FFI surface for watching a live source: a rolling window of the newest
//! scans, kept synced in the background, streamed to Dart as [`LiveUpdate`]s.
//!
//! Updates carry cache paths, not decoded data: Dart loads the frame it shows
//! with `parse_radar_file(path)`.

use std::sync::{Mutex, PoisonError};
#[cfg(not(target_arch = "wasm32"))]
use std::{ops::ControlFlow, path::Path, sync::Arc};

use darxen_fetch::{FetchErrorKind, SourceId, LIVE_URI_SCHEME};
#[cfg(not(target_arch = "wasm32"))]
use darxen_fetch::{AnyRemote, MonitorConfig, MonitorUpdate, RadarCache, RadarMonitor};
use flutter_rust_bridge::frb;

use super::annotation::FrameCut;
#[cfg(not(target_arch = "wasm32"))]
use super::{annotation::frame_cut, radar::live_cache};
#[cfg(not(target_arch = "wasm32"))]
use crate::cut_memo::CutMemo;
use crate::frb_generated::StreamSink;

/// One cached scan in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveFrameInfo {
    /// The file in the cache, for `parse_radar_file`.
    pub path: String,
    /// Volume scan start, Unix seconds (UTC).
    pub scan_time_epoch: i64,
    /// Server ring slot it was downloaded from.
    pub seq: u16,
    /// What the scan is within the window: a SAILS repeat is
    /// [`FrameCut::Supplemental`] (`darxen_core::radar::classify_cuts`).
    pub cut: FrameCut,
    /// 1–3 for a supplemental cut (SAILS, MESO-SAILS 2 and 3), else 0.
    pub sails_index: u8,
}

/// The window after a poll (the first one comes straight from the cache).
pub struct LiveUpdate {
    /// ICAO id, upper case: `KTBW`.
    pub site: String,
    /// Product as given in the URI, upper case: `N0Q` (or the server
    /// directory, `P94R0`, when the URI named none).
    pub product: String,
    /// Up to `frame_count` newest scans, oldest first.
    pub frames: Vec<LiveFrameInfo>,
    /// Files downloaded by this poll.
    pub new_frames: u32,
    /// When the server was last listed, Unix seconds, if ever.
    pub listed_at_epoch: Option<i64>,
    /// When the next poll is due, Unix seconds.
    pub next_check_epoch: i64,
    /// The server could not be reached; `frames` came from the cache.
    pub offline: bool,
    /// Problems during this poll, joined.
    pub error: Option<String>,
    /// The most serious kind among them, for a message in plain words.
    pub error_kind: Option<LiveErrorKind>,
    /// How the server was last listed: `HTTPS`, `FTP`, or empty before the
    /// first listing.
    pub transport: String,
    /// Listed by FTP because HTTPS is unavailable.
    pub transport_fallback: bool,
    /// The server has no files for this product and none are cached: an
    /// empty directory (some tilts exist but are never filled).
    pub no_frames: bool,
}

/// What sort of failure a [`LiveUpdate::error`] is (`FetchErrorKind`), from
/// least to most serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveErrorKind {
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

impl From<FetchErrorKind> for LiveErrorKind {
    fn from(kind: FetchErrorKind) -> Self {
        match kind {
            FetchErrorKind::Invalid => LiveErrorKind::Invalid,
            FetchErrorKind::NoFrames => LiveErrorKind::NoFrames,
            FetchErrorKind::Missing => LiveErrorKind::Missing,
            FetchErrorKind::BadData => LiveErrorKind::BadData,
            FetchErrorKind::Unreachable => LiveErrorKind::Unreachable,
            FetchErrorKind::Storage => LiveErrorKind::Storage,
        }
    }
}

/// A watched `live://` source. Create it, then [`LiveWatch::subscribe`].
///
/// Native only: on the web [`LiveWatch::new`] fails, and the app watches
/// with `WebLiveWatch` (Dart, over `api::web_live`) instead. The API is the
/// same on every target, so the generated bindings are too.
#[frb(opaque)]
pub struct LiveWatch {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    source: SourceId,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    product_label: String,
    frame_count: Mutex<u32>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    paused: Mutex<bool>,
    /// The cache at creation: a later `set_radar_cache_dir` does not move a
    /// running watch.
    #[cfg(not(target_arch = "wasm32"))]
    cache: Arc<RadarCache<AnyRemote>>,
    #[cfg(not(target_arch = "wasm32"))]
    monitor: Mutex<Option<RadarMonitor>>,
}

impl LiveWatch {
    /// Validates `uri` (`live://<site>[/<product>]`); nothing is fetched
    /// until [`LiveWatch::subscribe`].
    #[frb(sync)]
    pub fn new(uri: String, frame_count: u32) -> Result<LiveWatch, String> {
        let source = SourceId::parse_live_uri(&uri).map_err(|e| e.to_string())?;
        if cfg!(target_arch = "wasm32") {
            return Err(format!("{uri}: on the web, live sources are watched by WebLiveWatch"));
        }
        Ok(LiveWatch {
            product_label: product_label(&uri, &source),
            source,
            frame_count: Mutex::new(frame_count.max(1)),
            paused: Mutex::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            cache: live_cache(),
            #[cfg(not(target_arch = "wasm32"))]
            monitor: Mutex::new(None),
        })
    }

    /// Starts watching and streams every update: first the cached window
    /// (no network), then one per poll. Subscribing again replaces the
    /// previous stream; closing the stream stops the watch.
    pub fn subscribe(&self, sink: StreamSink<LiveUpdate>) {
        #[cfg(target_arch = "wasm32")]
        drop(sink); // never constructed on the web
        #[cfg(not(target_arch = "wasm32"))]
        {
            let site = self.source.site().to_ascii_uppercase();
            let product = self.product_label.clone();
            let config = MonitorConfig { frame_count: *lock(&self.frame_count) as usize, ..MonitorConfig::default() };
            let mut cuts = CutMemo::default();
            let monitor = RadarMonitor::start(Arc::clone(&self.cache), self.source.clone(), config, move |update| {
                match sink.add(live_update(&site, &product, update, &mut cuts)) {
                    Ok(()) => ControlFlow::Continue(()),
                    Err(_) => ControlFlow::Break(()), // the Dart stream is gone
                }
            });
            if *lock(&self.paused) {
                monitor.set_paused(true);
            }
            if let Some(previous) = lock(&self.monitor).replace(monitor) {
                stop_in_background(previous);
            }
        }
    }

    /// Polls now instead of waiting for the next expected scan.
    #[frb(sync)]
    pub fn poll_now(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(monitor) = lock(&self.monitor).as_ref() {
            monitor.poll_now();
        }
    }

    /// Pauses polling while the app is out of sight, or resumes it: back in
    /// view, it polls at once for the scans missed (unless it polled within
    /// the last 20 s), and errors retry after 15 s rather than the backoff
    /// they had reached. See `RadarMonitor::set_paused`.
    #[frb(sync)]
    pub fn set_paused(&self, paused: bool) {
        *lock(&self.paused) = paused;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(monitor) = lock(&self.monitor).as_ref() {
            monitor.set_paused(paused);
        }
    }

    /// Resizes the window (at most 60): growing it downloads older scans,
    /// shrinking it trims the next update.
    #[frb(sync)]
    pub fn set_frame_count(&self, n: u32) {
        *lock(&self.frame_count) = n.max(1);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(monitor) = lock(&self.monitor).as_ref() {
            monitor.set_frame_count(n as usize);
        }
    }

    /// Stops watching. Returns at once; a poll in progress finishes in the
    /// background and the server connection is closed.
    #[frb(sync)]
    pub fn stop(&self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(monitor) = lock(&self.monitor).take() {
            stop_in_background(monitor);
        }
    }
}

impl Drop for LiveWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(not(target_arch = "wasm32"))]
/// Joining waits for a poll in progress (up to the FTP timeouts), which must
/// not block the Dart thread that called.
fn stop_in_background(monitor: RadarMonitor) {
    std::thread::spawn(move || monitor.stop());
}

/// The product as the URI spelled it (`live://KTBW/N0Q` → `N0Q`).
pub(crate) fn product_label(uri: &str, source: &SourceId) -> String {
    uri.get(LIVE_URI_SCHEME.len()..)
        .and_then(|rest| rest.split('/').nth(1))
        .filter(|p| !p.is_empty())
        .unwrap_or(source.product().name())
        .to_ascii_uppercase()
}

#[cfg(not(target_arch = "wasm32"))]
fn live_update(site: &str, product: &str, update: MonitorUpdate, cuts: &mut CutMemo) -> LiveUpdate {
    let paths: Vec<&Path> = update.frames.iter().map(|f| f.path.as_path()).collect();
    let kinds = cuts.classify(&paths);
    LiveUpdate {
        site: site.to_owned(),
        product: product.to_owned(),
        frames: update
            .frames
            .iter()
            .zip(kinds)
            .map(|(f, kind)| {
                let (cut, sails_index) = frame_cut(kind);
                LiveFrameInfo {
                    path: f.path.to_string_lossy().into_owned(),
                    scan_time_epoch: f.scan_time.timestamp(),
                    seq: f.seq,
                    cut,
                    sails_index,
                }
            })
            .collect(),
        new_frames: update.new_frames as u32,
        listed_at_epoch: update.listed_at.map(|t| t.timestamp()),
        next_check_epoch: update.next_check.timestamp(),
        offline: update.offline,
        error: (!update.errors.is_empty()).then(|| update.errors.join("; ")),
        error_kind: update.error_kind.map(LiveErrorKind::from),
        transport: update.via.map_or(String::new(), |via| via.transport.to_string()),
        transport_fallback: update.via.is_some_and(|via| via.fallback),
        no_frames: update.no_frames,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_labels_follow_the_uri() {
        let label = |uri: &str| product_label(uri, &SourceId::parse_live_uri(uri).unwrap());
        assert_eq!(label("live://KTBW/N0Q"), "N0Q");
        assert_eq!(label("live://ktbw/n0q/"), "N0Q");
        assert_eq!(label("live://KTBW"), "P94R0");
        assert_eq!(label("live://KTBW/"), "P94R0");
    }

    #[test]
    fn invalid_uris_are_rejected_without_fetching() {
        assert!(LiveWatch::new("live://".into(), 12).is_err());
        assert!(LiveWatch::new("file:///tmp/x".into(), 12).is_err());
    }
}
