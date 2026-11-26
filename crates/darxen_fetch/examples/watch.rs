//! Watches a live NEXRAD source and prints every update.
//!
//! ```text
//! cargo run -p darxen_fetch --example watch -- KTBW N0Q 12
//! ```
//!
//! Arguments: site, product (default `N0Q`), frame count (default 12), and
//! optionally a cache directory (default: the usual cache). Every `LIST`,
//! `RETR` and connection release is logged, to check the monitor's
//! etiquette against the NWS server. Ctrl-C to quit.

use std::{ops::ControlFlow, path::PathBuf, sync::Arc};

use darxen_fetch::{
    chrono::{DateTime, SecondsFormat, Utc},
    default_cache_dir,
    listing::RingListing,
    remote::{NwsRemote, RadarRemote, Via},
    CacheConfig, FetchError, MonitorConfig, MonitorUpdate, RadarCache, RadarMonitor, SourceId,
};

/// The shared NWS remote (HTTPS, falling back to FTP), logging every
/// request.
struct Logged(NwsRemote);

impl RadarRemote for Logged {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let result = self.0.list(source, now);
        match &result {
            Ok(listing) => log(&format!(
                "LIST {} → {} entries{}",
                source.remote_dir(),
                listing.newest_first.len(),
                self.0.transport(source).map_or(String::new(), |v| format!(
                    " via {}{}",
                    v.transport,
                    if v.fallback { " (fallback)" } else { "" }
                )),
            )),
            Err(e) => log(&format!("LIST {} failed: {e}", source.remote_dir())),
        }
        result
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let result = self.0.retrieve(source, seq);
        match &result {
            Ok(bytes) => log(&format!("RETR sn.{seq:04} → {} bytes", bytes.len())),
            Err(e) => log(&format!("RETR sn.{seq:04} failed: {e}")),
        }
        result
    }

    fn release(&mut self) {
        log("release: connection closed");
        self.0.release();
    }

    fn transport(&self, source: &SourceId) -> Option<Via> {
        self.0.transport(source)
    }
}

fn log(message: &str) {
    println!("{} {message}", Utc::now().format("%H:%M:%S"));
}

fn time(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn report(update: &MonitorUpdate) {
    let newest = update.frames.last().map_or_else(|| "none".to_owned(), |f| time(f.scan_time));
    log(&format!(
        "update: {} frames, {} new, newest scan {newest}, next check {}{}",
        update.frames.len(),
        update.new_frames,
        time(update.next_check),
        if update.offline { ", OFFLINE (cached)" } else { "" },
    ));
    for error in &update.errors {
        log(&format!("  error: {error}"));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(site), product) = (args.next(), args.next()) else {
        eprintln!("usage: watch <SITE> [PRODUCT=N0Q] [FRAMES=12] [CACHE_DIR]");
        std::process::exit(2);
    };
    let source = SourceId::new(&site, product.as_deref().unwrap_or("N0Q"))?;
    let frame_count = args.next().map(|n| n.parse()).transpose()?.unwrap_or(12);
    let root = args.next().map_or_else(default_cache_dir, PathBuf::from);

    log(&format!("watching {source} ({frame_count} frames), cache {}", root.display()));
    let cache = Arc::new(RadarCache::new(CacheConfig::new(root), Logged(NwsRemote::shared())));
    let config = MonitorConfig { frame_count, ..MonitorConfig::default() };
    let _monitor = RadarMonitor::start(cache, source, config, |update| {
        report(&update);
        ControlFlow::Continue(())
    });
    loop {
        std::thread::park();
    }
}
