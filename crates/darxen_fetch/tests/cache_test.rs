//! `RadarCache` against an in-memory NWS ring: what gets listed, what gets
//! downloaded, and what ends up on disk.

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use darxen_core::radar::wmo::frame;
use darxen_fetch::{remote::FakeRemote, CacheConfig, FetchError, RadarCache, SourceId};

/// The KTBW P94 sample with its volume scan time replaced by `scan`.
fn sweep_at(scan: DateTime<Utc>) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/fixtures/p94r0-sample.sn");
    let mut bytes = std::fs::read(path).unwrap();
    let message = bytes.len() - frame(&bytes).unwrap().message.len();
    // PDB HW21 (date, days since 1969-12-31) and HW22–23 (seconds after midnight).
    let days = scan.timestamp().div_euclid(86_400) + 1;
    let seconds = scan.timestamp().rem_euclid(86_400);
    bytes[message + 40..message + 42].copy_from_slice(&(days as u16).to_be_bytes());
    bytes[message + 42..message + 46].copy_from_slice(&(seconds as u32).to_be_bytes());
    bytes
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// A fake server, a temporary cache directory and a settable clock.
struct Env {
    dir: tempfile::TempDir,
    remote: FakeRemote,
    source: SourceId,
    now: Arc<Mutex<DateTime<Utc>>>,
    /// Scan time of the next product pushed.
    next_scan: DateTime<Utc>,
}

impl Env {
    fn new() -> Self {
        let start = at("2026-12-31T23:30:00Z");
        Env {
            dir: tempfile::tempdir().unwrap(),
            remote: FakeRemote::new(),
            source: SourceId::new("KTBW", "N0Q").unwrap(),
            now: Arc::new(Mutex::new(start)),
            next_scan: start,
        }
    }

    /// Adds `n` scans five minutes apart, each listed a minute after its
    /// scan time, and moves the clock past the last. Returns the slots.
    fn push(&mut self, n: usize) -> Vec<u16> {
        (0..n)
            .map(|_| {
                let scan = self.next_scan;
                self.next_scan += TimeDelta::minutes(5);
                let mtime = scan + TimeDelta::minutes(1);
                *self.now.lock().unwrap() = mtime + TimeDelta::seconds(20);
                self.remote.push(&self.source, sweep_at(scan), mtime)
            })
            .collect()
    }

    fn advance(&self, by: TimeDelta) {
        *self.now.lock().unwrap() += by;
    }

    fn config(&self) -> CacheConfig {
        CacheConfig::new(self.dir.path())
    }

    fn cache(&self, config: CacheConfig) -> RadarCache<FakeRemote> {
        let now = Arc::clone(&self.now);
        RadarCache::new(config, self.remote.clone()).with_clock(Arc::new(move || *now.lock().unwrap()))
    }

    /// Scan times of the last `n` products pushed, oldest first.
    fn last_scans(&self, n: i64) -> Vec<DateTime<Utc>> {
        (1..=n).rev().map(|i| self.next_scan - TimeDelta::minutes(5 * i)).collect()
    }

    fn files_on_disk(&self) -> Vec<String> {
        let dir = self.dir.path().join("level3/ktbw/DS.p94r0");
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.sort();
        names
    }
}

fn no_recheck_delay(mut config: CacheConfig) -> CacheConfig {
    config.min_recheck_interval = Duration::ZERO;
    config
}

#[test]
fn cold_cache_downloads_only_the_newest_requested_frames() {
    let mut env = Env::new();
    env.push(20);
    let cache = env.cache(env.config());

    let report = cache.sync(&env.source, 5).unwrap();
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (1, 5));
    assert_eq!((report.listed, report.downloaded, report.errors.len()), (true, 5, 0));
    let scans: Vec<_> = report.frames.iter().map(|f| f.scan_time).collect();
    assert_eq!(scans, env.last_scans(5), "newest five, oldest first");
    assert_eq!(report.frames.iter().map(|f| f.seq).collect::<Vec<_>>(), [15, 16, 17, 18, 19]);

    // Files are named after scan time, listed mtime and slot.
    let last = report.frames.last().unwrap();
    assert_eq!(last.ftp_mtime, last.scan_time + TimeDelta::minutes(1));
    let name = last.path.file_name().unwrap().to_str().unwrap();
    assert_eq!(name, format!("{}_{}_0019.sn", last.scan_time.timestamp(), last.ftp_mtime.timestamp()));
    assert_eq!(std::fs::read(&last.path).unwrap(), sweep_at(last.scan_time));
}

#[test]
fn downloads_per_sync_are_capped() {
    let mut env = Env::new();
    env.push(20);
    let mut config = env.config();
    config.max_files_per_sync = 3;
    let cache = env.cache(config);

    let report = cache.sync(&env.source, 10).unwrap();
    assert_eq!(env.remote.retr_count(), 3);
    let scans: Vec<_> = report.frames.iter().map(|f| f.scan_time).collect();
    assert_eq!(scans, env.last_scans(3), "the cap keeps the newest");

    // The next sync picks up where this one stopped.
    env.remote.reset_counts();
    let cache = env.cache(no_recheck_delay(cache.config().clone()));
    let report = cache.sync(&env.source, 10).unwrap();
    assert_eq!(env.remote.retr_count(), 3);
    assert_eq!(report.frames.len(), 6);
}

#[test]
fn warm_cache_with_an_unchanged_ring_downloads_nothing() {
    let mut env = Env::new();
    env.push(12);
    let cache = env.cache(no_recheck_delay(env.config()));
    let first = cache.sync(&env.source, 5).unwrap();

    env.remote.reset_counts();
    env.advance(TimeDelta::seconds(90));
    let second = cache.sync(&env.source, 5).unwrap();
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (1, 0));
    assert!(second.listed);
    assert_eq!(second.downloaded, 0);
    assert_eq!(second.frames, first.frames);

    // Also after a restart: a new cache over the same directory.
    env.remote.reset_counts();
    let restarted = env.cache(no_recheck_delay(env.config()));
    assert_eq!(restarted.sync(&env.source, 5).unwrap().frames, first.frames);
    assert_eq!(env.remote.retr_count(), 0);
}

#[test]
fn new_sweeps_across_the_ring_wrap_and_new_year_download_only_themselves() {
    let mut env = Env::new();
    env.remote.set_next_seq(&env.source, 246);
    assert_eq!(env.push(5), [246, 247, 248, 249, 250]);
    let cache = env.cache(no_recheck_delay(env.config()));
    cache.sync(&env.source, 5).unwrap();

    env.remote.reset_counts();
    assert_eq!(env.push(2), [0, 1], "the ring wraps");
    let now = *env.now.lock().unwrap();
    assert_eq!(now, at("2027-01-01T00:01:20Z"), "listed after the new year");

    let report = cache.sync(&env.source, 5).unwrap();
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (1, 2));
    assert_eq!(report.downloaded, 2);
    assert_eq!(report.frames.iter().map(|f| f.seq).collect::<Vec<_>>(), [248, 249, 250, 0, 1]);
    let scans: Vec<_> = report.frames.iter().map(|f| f.scan_time).collect();
    assert_eq!(scans, env.last_scans(5));
    assert_eq!(scans[2], at("2026-12-31T23:50:00Z"));
    assert_eq!(scans[4], at("2027-01-01T00:00:00Z"));
}

#[test]
fn fresh_cache_answers_without_touching_the_server() {
    let mut env = Env::new();
    env.push(3);
    let cache = env.cache(env.config()); // 60 s recheck interval
    let first = cache.fetch_latest(&env.source).unwrap();
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (1, 1));

    env.remote.reset_counts();
    env.advance(TimeDelta::seconds(30));
    assert_eq!(cache.fetch_latest(&env.source).unwrap(), first);
    // A restarted app within the interval: still no request.
    assert_eq!(env.cache(env.config()).fetch_latest(&env.source).unwrap(), first);
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (0, 0));

    // A new scan appears; it is picked up once the interval has passed.
    let now = *env.now.lock().unwrap();
    env.push(1);
    *env.now.lock().unwrap() = now + TimeDelta::seconds(10); // still within 60 s of the check
    assert_eq!(cache.fetch_latest(&env.source).unwrap(), first);
    assert_eq!(env.remote.list_count(), 0);

    env.advance(TimeDelta::seconds(60));
    let newer = cache.fetch_latest(&env.source).unwrap();
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (1, 1));
    assert!(newer.scan_time > first.scan_time);
    assert_eq!(cache.latest_cached(&env.source).unwrap(), Some(newer));
}

#[test]
fn pruning_bounds_the_frames_on_disk() {
    let mut env = Env::new();
    let mut config = no_recheck_delay(env.config());
    config.max_frames_per_product = 4;
    let cache = env.cache(config);
    for _ in 0..5 {
        env.push(2);
        cache.sync(&env.source, 3).unwrap();
        let frames = cache.cached_frames(&env.source).unwrap();
        assert!(frames.len() <= 4, "{} frames kept", frames.len());
    }
    let kept: Vec<_> = cache.cached_frames(&env.source).unwrap().iter().map(|f| f.scan_time).collect();
    assert_eq!(kept, env.last_scans(4), "the newest survive");
    let files = env.files_on_disk();
    assert_eq!(files.iter().filter(|n| n.ends_with(".sn")).count(), 4);
    assert!(files.iter().all(|n| n.ends_with(".sn") || n == ".last_check"), "{files:?}");
}

#[test]
fn offline_falls_back_to_the_cache() {
    let mut env = Env::new();
    env.push(4);
    let cache = env.cache(no_recheck_delay(env.config()));

    env.remote.set_offline(true);
    assert!(matches!(cache.fetch_latest(&env.source), Err(FetchError::Remote { .. })), "nothing cached yet");

    env.remote.set_offline(false);
    let cached = cache.fetch_latest(&env.source).unwrap();
    env.remote.set_offline(true);
    let report = cache.sync(&env.source, 1).unwrap();
    assert_eq!(report.frames, std::slice::from_ref(&cached));
    assert!(!report.listed);
    assert!(matches!(report.errors[..], [FetchError::Remote { op: "LIST", .. }]));
    assert_eq!(cache.fetch_latest(&env.source).unwrap(), cached);
}

#[test]
fn invalid_downloads_are_never_cached() {
    let mut env = Env::new();
    env.push(1);
    let mtime = *env.now.lock().unwrap();
    env.remote.push(&env.source, b"<html>503 Service Unavailable</html>".to_vec(), mtime);
    let cache = env.cache(no_recheck_delay(env.config()));

    let report = cache.sync(&env.source, 2).unwrap();
    assert_eq!(report.downloaded, 1);
    assert_eq!(report.frames.len(), 1, "the valid one");
    assert!(matches!(report.errors[..], [FetchError::InvalidFrame { .. }]), "{:?}", report.errors);
    assert_eq!(env.files_on_disk().iter().filter(|n| n.ends_with(".sn")).count(), 1);
    assert!(!env.files_on_disk().iter().any(|n| n.ends_with(".tmp")));

    // A velocity directory holding a reflectivity product is rejected too.
    let velocity = SourceId::new("KTBW", "N0U").unwrap();
    env.remote.push(&velocity, sweep_at(env.next_scan), mtime);
    let err = cache.fetch_latest(&velocity).unwrap_err();
    assert!(err.to_string().contains("product code 94 where 99 was expected"), "{err}");
}

#[test]
fn unknown_site_with_empty_ring_reports_no_frames() {
    let env = Env::new();
    let cache = env.cache(env.config());
    let err = cache.fetch_latest(&SourceId::new("KXYZ", "N0Q").unwrap()).unwrap_err();
    assert!(matches!(err, FetchError::NoFrames(_)), "{err}");
}

#[test]
fn a_slot_rewritten_on_the_next_lap_is_downloaded_again() {
    let mut env = Env::new();
    env.remote.set_next_seq(&env.source, 7);
    env.push(1);
    let cache = env.cache(no_recheck_delay(env.config()));
    let old = cache.fetch_latest(&env.source).unwrap();

    // 251 products later the same slot holds a new scan.
    env.next_scan += TimeDelta::minutes(5 * 250);
    env.remote.set_next_seq(&env.source, 7);
    env.push(1);
    env.remote.reset_counts();
    let new = cache.fetch_latest(&env.source).unwrap();
    assert_eq!(env.remote.retr_count(), 1);
    assert_eq!((old.seq, new.seq), (7, 7));
    assert!(new.scan_time > old.scan_time);
}

#[test]
fn another_source_syncs_in_the_middle_of_a_backfill() {
    let mut env = Env::new();
    env.push(6);
    let other = SourceId::new("KMLB", "N0Q").unwrap();
    let scan = at("2026-12-31T23:30:00Z");
    env.remote.push(&other, sweep_at(scan), scan + TimeDelta::minutes(1));
    let cache = env.cache(env.config());

    let mut during = None;
    let report = cache
        .sync_with_progress(&env.source, 6, false, |_| {
            // One file into the first source's sync, with five to go. A lock
            // held for the whole sync would deadlock here.
            during = Some((env.remote.retr_count(), cache.sync(&other, 1).unwrap().downloaded));
        }, || true)
        .unwrap();
    assert_eq!(during, Some((1, 1)));
    assert_eq!(report.downloaded, 6);
}

#[test]
fn concurrent_syncs_of_one_source_download_each_frame_once() {
    let mut env = Env::new();
    env.push(6);
    let cache = env.cache(env.config());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| assert_eq!(cache.sync(&env.source, 6).unwrap().frames.len(), 6));
        }
    });
    assert_eq!((env.remote.list_count(), env.remote.retr_count()), (1, 6));
}
