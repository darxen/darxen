//! `RadarMonitor` against an in-memory NWS ring. The schedule is so long that
//! nothing happens on its own except backfill; polls are driven with
//! `poll_now`, and updates arrive on a channel.

use std::{
    ops::ControlFlow,
    path::Path,
    sync::{
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use chrono::{DateTime, TimeDelta, Utc};
use darxen_core::radar::wmo::frame;
use darxen_fetch::{
    remote::FakeRemote, CacheConfig, FetchErrorKind, MonitorConfig, MonitorUpdate, PollSchedule, RadarCache, RadarMonitor, SourceId,
};

const TIMEOUT: Duration = Duration::from_secs(10);

/// The KTBW P94 sample with its volume scan time replaced by `scan`.
fn sweep_at(scan: DateTime<Utc>) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/fixtures/p94r0-sample.sn");
    let mut bytes = std::fs::read(path).unwrap();
    let message = bytes.len() - frame(&bytes).unwrap().message.len();
    let days = scan.timestamp().div_euclid(86_400) + 1;
    let seconds = scan.timestamp().rem_euclid(86_400);
    bytes[message + 40..message + 42].copy_from_slice(&(days as u16).to_be_bytes());
    bytes[message + 42..message + 46].copy_from_slice(&(seconds as u32).to_be_bytes());
    bytes
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// Every interval an hour, and the connection never released early, so the
/// monitor only polls when told to (or to backfill).
fn long_schedule() -> PollSchedule {
    let hour = Duration::from_secs(3600);
    PollSchedule {
        min_recheck_interval: hour,
        overdue_interval: hour,
        stale_interval: hour,
        empty_interval: hour,
        error_backoff: hour,
        max_error_backoff: hour,
        release_after: Duration::MAX,
        ..PollSchedule::default()
    }
}

/// An update and how many `LIST`s the server had served when it was sent.
type Seen = (MonitorUpdate, usize);

struct Env {
    _dir: tempfile::TempDir,
    remote: FakeRemote,
    source: SourceId,
    now: Arc<Mutex<DateTime<Utc>>>,
    next_scan: DateTime<Utc>,
    cache: Arc<RadarCache<FakeRemote>>,
}

impl Env {
    fn new(max_files_per_sync: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let remote = FakeRemote::new();
        let start = at("2026-11-17T12:00:00Z");
        let now = Arc::new(Mutex::new(start));
        let clock = Arc::clone(&now);
        let config = CacheConfig { max_files_per_sync, ..CacheConfig::new(dir.path()) };
        let cache = Arc::new(
            RadarCache::new(config, remote.clone()).with_clock(Arc::new(move || *clock.lock().unwrap())),
        );
        Env { _dir: dir, remote, source: SourceId::new("KTBW", "N0Q").unwrap(), now, next_scan: start, cache }
    }

    /// Adds `n` scans five minutes apart, each listed a minute after its
    /// scan time, and moves the clock past the last.
    fn push(&mut self, n: usize) {
        for _ in 0..n {
            let scan = self.next_scan;
            self.next_scan += TimeDelta::minutes(5);
            let mtime = scan + TimeDelta::minutes(1);
            *self.now.lock().unwrap() = mtime + TimeDelta::seconds(20);
            self.remote.push(&self.source, sweep_at(scan), mtime);
        }
    }

    /// Moves the clock past the cache's recheck interval.
    fn advance(&self) {
        *self.now.lock().unwrap() += TimeDelta::minutes(2);
    }

    fn start(&self, frame_count: usize) -> (RadarMonitor, Receiver<Seen>) {
        let (tx, rx) = mpsc::channel();
        let remote = self.remote.clone();
        let config = MonitorConfig { frame_count, schedule: long_schedule() };
        let monitor = RadarMonitor::start(Arc::clone(&self.cache), self.source.clone(), config, move |update| {
            match tx.send((update, remote.list_count())) {
                Ok(()) => ControlFlow::Continue(()),
                Err(_) => ControlFlow::Break(()),
            }
        });
        (monitor, rx)
    }

    /// Scan times of the last `n` products pushed, oldest first.
    fn last_scans(&self, n: usize) -> Vec<DateTime<Utc>> {
        (1..=n).rev().map(|i| self.next_scan - TimeDelta::minutes(5 * i as i64)).collect()
    }
}

fn next(rx: &Receiver<Seen>) -> Seen {
    rx.recv_timeout(TIMEOUT).expect("an update")
}

fn scans(update: &MonitorUpdate) -> Vec<DateTime<Utc>> {
    update.frames.iter().map(|f| f.scan_time).collect()
}

#[test]
fn the_first_update_comes_from_the_cache_alone() {
    let mut env = Env::new(15);
    env.push(5);
    env.cache.sync(&env.source, 3).unwrap();
    env.remote.reset_counts();

    let (monitor, rx) = env.start(4);
    let (first, lists) = next(&rx);
    assert_eq!(lists, 0, "no network before the first update");
    assert_eq!(scans(&first), env.last_scans(3), "whatever was cached");
    assert_eq!(first.new_frames, 0);
    assert!(!first.offline && first.errors.is_empty());
    assert_eq!(first.error_kind, None);
    assert!(first.listed_at.is_some(), "the earlier sync's listing time");

    // Then the first real poll fills the window.
    let (polled, lists) = next(&rx);
    assert_eq!(lists, 1);
    assert_eq!(scans(&polled), env.last_scans(4));
    assert_eq!(polled.new_frames, 1);
    monitor.stop();
}

#[test]
fn backfill_new_scans_resizing_offline_and_stop() {
    let mut env = Env::new(5);
    env.push(20);
    let (monitor, rx) = env.start(12);

    let (first, _) = next(&rx);
    assert!(first.frames.is_empty());

    // The newest scan goes out as soon as it is in, before the backfill.
    let (newest, _) = next(&rx);
    assert_eq!(scans(&newest), env.last_scans(1));
    assert_eq!(newest.new_frames, 1);

    // Backfill: 5 files per sync, polled back to back until 12 are cached.
    let mut sizes = Vec::new();
    let full = loop {
        let (update, _) = next(&rx);
        assert!(update.errors.is_empty(), "{:?}", update.errors);
        sizes.push(update.frames.len());
        if update.frames.len() == 12 {
            break update;
        }
    };
    assert_eq!(sizes, [5, 10, 12]);
    assert_eq!(scans(&full), env.last_scans(12));
    assert_eq!(env.remote.retr_count(), 12, "nothing downloaded twice");
    assert!(full.next_check - env.cache.now() >= TimeDelta::minutes(30), "then waits for the long schedule");
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "backfill stops once full");

    // A new scan arrives.
    env.push(1);
    env.advance();
    monitor.poll_now();
    let (update, _) = next(&rx);
    assert_eq!(update.new_frames, 1);
    assert_eq!(scans(&update), env.last_scans(12));
    assert_eq!(update.listed_at, Some(env.cache.now()));

    // Shrinking the window trims the next update.
    monitor.set_frame_count(4);
    let (update, _) = next(&rx);
    assert_eq!(scans(&update), env.last_scans(4));
    assert_eq!(update.new_frames, 0);

    // Offline: the cached window is kept and flagged.
    env.remote.set_offline(true);
    env.advance();
    monitor.poll_now();
    let (update, _) = next(&rx);
    assert!(update.offline);
    assert_eq!(update.errors.len(), 1, "{:?}", update.errors);
    assert_eq!(update.error_kind, Some(FetchErrorKind::Unreachable));
    assert_eq!(scans(&update), env.last_scans(4));

    // Stopping joins promptly and closes the connection.
    assert_eq!(env.remote.release_count(), 0);
    let started = Instant::now();
    monitor.stop();
    assert!(started.elapsed() < Duration::from_secs(2), "stop took {:?}", started.elapsed());
    assert_eq!(env.remote.release_count(), 1);
}

#[test]
fn a_short_ring_does_not_backfill_forever() {
    let mut env = Env::new(5);
    env.push(3);
    let (monitor, rx) = env.start(12);
    next(&rx);
    let (newest, _) = next(&rx);
    assert_eq!(newest.frames.len(), 1, "the newest scan first");
    let (update, _) = next(&rx);
    assert_eq!(update.frames.len(), 3);
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err(), "no busy loop on a short ring");
    assert_eq!(env.remote.list_count(), 1);
    monitor.stop();
}

#[test]
fn a_grown_window_backfills_past_old_cached_scans() {
    // Scans from two days ago fill the cache: enough files for any window,
    // but none of them belong in it.
    let mut env = Env::new(5);
    env.push(12);
    for _ in 0..3 {
        env.advance();
        env.cache.sync(&env.source, 12).unwrap();
    }
    env.next_scan += TimeDelta::days(2);
    env.push(20);

    let (monitor, rx) = env.start(4);
    next(&rx);
    next(&rx); // the newest scan alone
    let (update, _) = next(&rx);
    assert_eq!(scans(&update), env.last_scans(4));

    // Growing the window lists again at once, and the backfill keeps
    // listing, though the last check was moments ago and the cache holds
    // 12 frames.
    monitor.set_frame_count(12);
    let full = loop {
        let (update, _) = next(&rx);
        assert!(update.errors.is_empty(), "{:?}", update.errors);
        if update.next_check > env.cache.now() {
            break update;
        }
    };
    assert_eq!(scans(&full), env.last_scans(12));
    monitor.stop();
}

#[test]
fn break_from_the_callback_ends_the_thread() {
    let mut env = Env::new(15);
    env.push(2);
    let calls = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&calls);
    let config = MonitorConfig { frame_count: 2, schedule: long_schedule() };
    let monitor = RadarMonitor::start(Arc::clone(&env.cache), env.source.clone(), config, move |_| {
        *counted.lock().unwrap() += 1;
        ControlFlow::Break(())
    });

    let deadline = Instant::now() + TIMEOUT;
    while env.remote.release_count() == 0 {
        assert!(Instant::now() < deadline, "the thread did not exit");
        std::thread::sleep(Duration::from_millis(5));
    }
    monitor.poll_now();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(*calls.lock().unwrap(), 1, "no updates after Break");
    assert_eq!(env.remote.list_count(), 0, "it never polled");
    monitor.stop();
}

#[test]
fn dropping_the_receiver_stops_the_monitor() {
    let mut env = Env::new(15);
    env.push(2);
    let (monitor, rx) = env.start(2);
    next(&rx);
    drop(rx);
    // The next send fails, the callback breaks, and the thread exits.
    env.advance();
    monitor.poll_now();
    let deadline = Instant::now() + TIMEOUT;
    while env.remote.release_count() == 0 {
        assert!(Instant::now() < deadline, "the thread did not exit");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(monitor);
}

#[test]
fn pausing_holds_the_schedule_and_resuming_catches_up() {
    let mut env = Env::new(5);
    env.push(3);
    let (monitor, rx) = env.start(3);
    loop {
        let (update, _) = next(&rx);
        if update.frames.len() == 3 && update.next_check > env.cache.now() {
            break;
        }
    }

    // Back again moments after the last poll: no extra poll.
    monitor.set_paused(true);
    monitor.set_paused(false);
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "within resume_gap of the last poll");

    // Paused: the connection is closed, and nothing polls.
    monitor.set_paused(true);
    let deadline = Instant::now() + TIMEOUT;
    while env.remote.release_count() == 0 {
        assert!(Instant::now() < deadline, "the paused monitor releases the connection");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());

    // Back after a while, with the network still down: polls at once, and
    // the error backoff starts from `resume_retry`, not the hour-long one.
    env.push(1);
    env.advance();
    env.remote.set_offline(true);
    monitor.set_paused(false);
    let (update, _) = next(&rx);
    assert!(update.offline, "polled");
    let schedule = PollSchedule::default();
    assert_eq!((update.next_check - env.cache.now()).to_std().unwrap(), schedule.resume_retry);

    // The retries double from there.
    monitor.poll_now();
    let (update, _) = next(&rx);
    assert_eq!((update.next_check - env.cache.now()).to_std().unwrap(), schedule.resume_retry * 2);

    // Once the network is back, the window catches up on the missed scan.
    env.remote.set_offline(false);
    monitor.poll_now();
    let (update, _) = next(&rx);
    assert!(!update.offline);
    assert_eq!(scans(&update), env.last_scans(3));
    assert!(update.next_check - env.cache.now() >= TimeDelta::minutes(30), "the long schedule again");
}
