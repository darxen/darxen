//! The pure parts of a live watch, for the web app's watcher
//! (`app/lib/src/web_live_watch.dart`).
//!
//! A browser has no threads to block, no sockets and no files, so the web
//! app fetches with the browser and stores frames itself. Everything else
//! the native [`darxen_fetch::RadarMonitor`] decides comes from here, so both
//! read the server, validate frames, classify SAILS cuts and pace their
//! polls the same way. Compiled on every target: native `cargo test` covers
//! it.

use std::{path::PathBuf, time::Duration};

use darxen_core::radar::{parse_summary, CutKey};
use darxen_fetch::{
    chrono::DateTime, CacheFileName, listing::RingListing, validate_frame_bytes, CachedFrame, PollSchedule,
    PollState, SourceId,
};
use flutter_rust_bridge::frb;

use super::{annotation::frame_cut, live::LiveFrameInfo, radar::WEB_CACHE_PREFIX};
use crate::cut_memo::classify_window;

/// Where a `live://` source lives on the server and in the web cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSourceSpec {
    /// ICAO id, upper case: `KTBW`.
    pub site: String,
    /// Product as the URI spelled it, upper case: `N0Q` (`P94R0` when the
    /// URI named none), as `LiveUpdate::product`.
    pub product_label: String,
    /// Server directory below the base URL, with a trailing slash:
    /// `/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/`.
    pub remote_dir: String,
    /// Prefix of this source's in-memory frames:
    /// `webcache://ktbw/DS.p94r0/`.
    pub cache_prefix: String,
    /// The product code its files must carry, when known.
    pub product_code: Option<i16>,
}

/// One ring slot in a server listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingSlotDto {
    pub seq: u16,
    /// Server modification time, Unix seconds, to the minute.
    pub mtime_epoch: i64,
}

/// A validated frame: where it is kept, and what the poll schedule and the
/// SAILS classifier need from it.
#[derive(Debug, Clone, PartialEq)]
pub struct WebFrameMeta {
    /// `webcache://ktbw/DS.p94r0/<scan>_<mtime>_<seq>.sn`, as the native
    /// cache names its files; the key for `put_cached_frame_bytes` and
    /// `parse_radar_file`.
    pub path: String,
    /// Volume scan start (the cut's own), Unix seconds.
    pub scan_time_epoch: i64,
    pub mtime_epoch: i64,
    pub seq: u16,
    pub size_bytes: u32,
    pub vcp: i16,
    pub volume_scan_number: u16,
    pub elevation_number: u16,
    pub elevation_deg: Option<f32>,
}

/// Parses `live://<site>[/<product>]`.
#[frb(sync)]
pub fn parse_live_source(uri: String) -> Result<LiveSourceSpec, String> {
    let source = SourceId::parse_live_uri(&uri).map_err(|e| e.to_string())?;
    Ok(LiveSourceSpec {
        site: source.site().to_ascii_uppercase(),
        product_label: super::live::product_label(&uri, &source),
        remote_dir: source.remote_dir(),
        cache_prefix: cache_prefix(&source),
        product_code: source.product().product_code(),
    })
}

fn cache_prefix(source: &SourceId) -> String {
    format!("{WEB_CACHE_PREFIX}{}/{}/", source.site(), source.product().dir())
}

/// The ring slots of an HTTPS directory index, newest first. Fails when the
/// page is not an `Index of /` page (a captive portal or error page must not
/// pass for an empty ring), as the native HTTPS transport does.
#[frb(sync)]
pub fn parse_ring_index_html(html: String) -> Result<Vec<RingSlotDto>, String> {
    let listing = RingListing::from_index_html(&html).ok_or("the server did not answer with a directory index")?;
    Ok(listing
        .newest_first
        .iter()
        .map(|e| RingSlotDto { seq: e.seq, mtime_epoch: e.mtime.timestamp() })
        .collect())
}

/// Checks `bytes`, downloaded from ring slot `seq` (listed at
/// `mtime_epoch`) of `source_uri`, is a Level III product of that source,
/// and reads what the watcher needs from its headers. The radials are not
/// decompressed.
#[frb(sync)]
pub fn inspect_frame_bytes(source_uri: String, seq: u16, mtime_epoch: i64, bytes: Vec<u8>) -> Result<WebFrameMeta, String> {
    let source = SourceId::parse_live_uri(&source_uri).map_err(|e| e.to_string())?;
    let file = || darxen_fetch::listing::seq_file_name(seq);
    let scan_time = validate_frame_bytes(&source, &bytes).map_err(|reason| format!("{source} {}: {reason}", file()))?;
    let summary = parse_summary(&bytes).map_err(|e| format!("{source} {}: {e}", file()))?;
    let mtime = DateTime::from_timestamp(mtime_epoch, 0).ok_or_else(|| format!("bad mtime {mtime_epoch}"))?;
    Ok(WebFrameMeta {
        path: format!("{}{}", cache_prefix(&source), CacheFileName { scan_time, mtime, seq }),
        scan_time_epoch: scan_time.timestamp(),
        mtime_epoch,
        seq,
        size_bytes: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        vcp: summary.vcp,
        volume_scan_number: summary.volume_scan_number,
        elevation_number: summary.elevation_number,
        elevation_deg: summary.elevation_deg,
    })
}

/// The window's frames (oldest first) as a `LiveUpdate` carries them, each
/// with its SAILS cut.
#[frb(sync)]
pub fn classify_web_window(frames: Vec<WebFrameMeta>) -> Vec<LiveFrameInfo> {
    let keys: Vec<Option<CutKey>> = frames.iter().map(|f| Some(cut_key(f))).collect();
    frames
        .iter()
        .zip(classify_window(&keys))
        .map(|(f, kind)| {
            let (cut, sails_index) = frame_cut(kind);
            LiveFrameInfo { path: f.path.clone(), scan_time_epoch: f.scan_time_epoch, seq: f.seq, cut, sails_index }
        })
        .collect()
}

fn cut_key(f: &WebFrameMeta) -> CutKey {
    CutKey {
        scan_epoch: f.scan_time_epoch,
        vcp: f.vcp,
        volume_scan_number: f.volume_scan_number,
        elevation_number: f.elevation_number,
        elevation_deg: f.elevation_deg,
    }
}

/// Seconds until the next poll after one at `now_epoch` that left `frames`
/// (the window, oldest first): [`PollSchedule::next_delay`] with the default
/// schedule, the native monitor's cadence and backoff. `resumed`: the
/// failures began with the first poll after the app came back into view.
#[frb(sync)]
pub fn next_poll_delay_secs(
    now_epoch: i64,
    frames: Vec<WebFrameMeta>,
    consecutive_errors: u32,
    backfill: bool,
    resumed: bool,
) -> u32 {
    let Some(now) = DateTime::from_timestamp(now_epoch, 0) else { return 60 };
    let frames: Vec<CachedFrame> = frames.iter().filter_map(cached_frame).collect();
    let state = PollState { consecutive_errors, backfill, resumed };
    secs(PollSchedule::default().next_delay(now, &frames, &state))
}

fn cached_frame(f: &WebFrameMeta) -> Option<CachedFrame> {
    Some(CachedFrame {
        path: PathBuf::from(&f.path),
        scan_time: DateTime::from_timestamp(f.scan_time_epoch, 0)?,
        ftp_mtime: DateTime::from_timestamp(f.mtime_epoch, 0)?,
        seq: f.seq,
        size_bytes: f.size_bytes.into(),
    })
}

/// Rounded up, so a wait never ends a moment early.
fn secs(d: Duration) -> u32 {
    let whole = d.as_secs() + u64::from(d.subsec_nanos() > 0);
    u32::try_from(whole).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use darxen_fetch::listing::RingListing;

    use super::*;
    use crate::api::{
        annotation::FrameCut,
        radar::{parse_radar_bytes, parse_radar_file, put_cached_frame_bytes, retain_cached_frames},
    };

    fn read(path: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn sources_parse_with_their_server_and_cache_paths() {
        let spec = parse_live_source("live://ktbw/n0q".into()).unwrap();
        assert_eq!(
            spec,
            LiveSourceSpec {
                site: "KTBW".into(),
                product_label: "N0Q".into(),
                remote_dir: "/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/".into(),
                cache_prefix: "webcache://ktbw/DS.p94r0/".into(),
                product_code: Some(94),
            }
        );
        assert_eq!(parse_live_source("live://KTBW".into()).unwrap().product_label, "P94R0");
        assert!(parse_live_source("live://".into()).is_err());
    }

    #[test]
    fn index_pages_list_like_the_native_parser() {
        let html = String::from_utf8(read("crates/darxen_fetch/tests/data/index_ktbw_p99v0.html")).unwrap();
        let slots = parse_ring_index_html(html.clone()).unwrap();
        let native = RingListing::from_index_html(&html).unwrap();
        assert!(!slots.is_empty());
        assert_eq!(slots.len(), native.newest_first.len());
        for (slot, entry) in slots.iter().zip(&native.newest_first) {
            assert_eq!((slot.seq, slot.mtime_epoch), (entry.seq, entry.mtime.timestamp()));
        }
        assert!(parse_ring_index_html("<html><title>Sign in</title></html>".into()).is_err());
    }

    #[test]
    fn frames_are_validated_and_inspected() {
        let bytes = read("crates/darxen_core/tests/samples/sails-krtx-supp.sn");
        let meta = inspect_frame_bytes("live://KRTX/N0Q".into(), 42, 1_795_000_020, bytes.clone()).unwrap();
        let summary = parse_summary(&bytes).unwrap();
        assert_eq!(meta.scan_time_epoch, summary.volume_scan_epoch);
        assert_eq!(meta.path, format!("webcache://krtx/DS.p94r0/{}_1795000020_0042.sn", summary.volume_scan_epoch));
        assert_eq!((meta.seq, meta.mtime_epoch, meta.size_bytes as usize), (42, 1_795_000_020, bytes.len()));
        assert_eq!((meta.vcp, meta.volume_scan_number, meta.elevation_number), (215, 13, 7));
        assert_eq!(meta.elevation_deg, Some(0.5));

        // Another product's file, and junk.
        let velocity = inspect_frame_bytes("live://KRTX/N0U".into(), 42, 1_795_000_020, bytes.clone());
        assert!(velocity.unwrap_err().contains("product code 94"), "wrong product");
        assert!(inspect_frame_bytes("live://KRTX/N0Q".into(), 42, 0, b"not a radar file".to_vec()).is_err());
        // A file cut short, as when fetched while tgftp was writing it. (The
        // length is checked, as the native cache does; the radials are
        // decoded when the frame is shown.)
        let partial = inspect_frame_bytes("live://KRTX/N0Q".into(), 42, 0, bytes[..bytes.len() - 100].to_vec());
        assert!(partial.unwrap_err().contains("truncated"));
        // A damaged header.
        let mut damaged = bytes;
        damaged[..40].fill(b'?');
        assert!(inspect_frame_bytes("live://KRTX/N0Q".into(), 42, 0, damaged).is_err());
    }

    #[test]
    fn web_cache_paths_decode_like_files_and_are_freed() {
        let rel = "crates/darxen_core/tests/fixtures/p94r0-sample.sn";
        let bytes = read(rel);
        let path = "webcache://ktbw/DS.p94r0/1_2_0003.sn".to_owned();
        put_cached_frame_bytes(path.clone(), bytes.clone()).unwrap();
        let from_memory = parse_radar_file(path.clone()).unwrap();
        let from_disk = parse_radar_file(format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert_eq!(from_memory.radial_bytes, from_disk.radial_bytes);
        assert_eq!(from_memory.info, from_disk.info);
        assert_eq!(from_memory.radial_bytes, parse_radar_bytes(bytes.clone()).unwrap().radial_bytes);

        let other = "webcache://ktbw/DS.p94r0/1_2_0004.sn".to_owned();
        let elsewhere = "webcache://ktlx/DS.p94r0/1_2_0004.sn".to_owned();
        put_cached_frame_bytes(other.clone(), bytes.clone()).unwrap();
        put_cached_frame_bytes(elsewhere.clone(), bytes).unwrap();
        assert_eq!(retain_cached_frames("webcache://ktbw/".into(), vec![other.clone()]), 1);
        assert!(parse_radar_file(path).err().unwrap().contains("not in the web cache"));
        assert!(parse_radar_file(other).is_ok());
        assert!(parse_radar_file(elsewhere).is_ok(), "another prefix is left alone");
        assert!(put_cached_frame_bytes("/tmp/x.sn".into(), vec![]).is_err());
    }

    fn meta(scan: i64, mtime: i64, elevation_number: u16) -> WebFrameMeta {
        WebFrameMeta {
            path: format!("webcache://krtx/DS.p94r0/{scan}_{mtime}_0001.sn"),
            scan_time_epoch: scan,
            mtime_epoch: mtime,
            seq: 1,
            size_bytes: 1000,
            vcp: 215,
            volume_scan_number: 13,
            elevation_number,
            elevation_deg: Some(0.5),
        }
    }

    #[test]
    fn windows_classify_their_sails_cuts() {
        let window = classify_web_window(vec![meta(0, 60, 1), meta(219, 240, 7)]);
        assert_eq!(
            window.iter().map(|f| (f.cut, f.sails_index)).collect::<Vec<_>>(),
            [(FrameCut::Base, 0), (FrameCut::Supplemental, 1)]
        );
        assert_eq!(window[1].path, meta(219, 240, 7).path);
        assert!(classify_web_window(vec![]).is_empty());
    }

    #[test]
    fn poll_delays_match_the_native_schedule() {
        let t0 = 1_795_000_000;
        let frames = vec![meta(t0, t0 + 60, 1), meta(t0 + 300, t0 + 360, 1), meta(t0 + 600, t0 + 660, 1)];
        let native: Vec<CachedFrame> = frames.iter().filter_map(cached_frame).collect();
        let schedule = PollSchedule::default();
        for (now, errors, backfill, resumed) in [
            (t0 + 700, 0, false, false),
            (t0 + 2000, 0, false, false),
            (t0 + 5000, 0, false, false),
            (t0 + 700, 3, false, false),
            (t0 + 700, 0, true, false),
            (t0 + 700, 1, false, true),
        ] {
            let state = PollState { consecutive_errors: errors, backfill, resumed };
            let expected = schedule.next_delay(DateTime::from_timestamp(now, 0).unwrap(), &native, &state);
            assert_eq!(
                next_poll_delay_secs(now, frames.clone(), errors, backfill, resumed),
                secs(expected),
                "now +{} errors {errors} backfill {backfill} resumed {resumed}",
                now - t0
            );
        }
        let empty = schedule.next_delay(DateTime::from_timestamp(t0, 0).unwrap(), &[], &PollState::default());
        assert_eq!(next_poll_delay_secs(t0, vec![], 0, false, false), secs(empty));
    }
}
