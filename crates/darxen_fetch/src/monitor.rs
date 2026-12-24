//! Watching a live source: keep the newest scans synced in the background.
//!
//! [`RadarMonitor`] runs one thread per watched source. Each poll syncs a
//! window of the newest [`MonitorConfig::frame_count`] scans through a
//! [`RadarCache`], reports a [`MonitorUpdate`], and sleeps until the next scan
//! is due, as decided by [`PollSchedule`]: about once per volume scan,
//! faster while backfilling the window, slower after errors or when the
//! radar has gone quiet.

use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    ops::ControlFlow,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
    },
    thread::{self, JoinHandle},
    time::Instant,
};

use chrono::{DateTime, Utc};

use crate::{remote::Via, CachedFrame, FetchErrorKind};
#[cfg(not(target_arch = "wasm32"))]
use crate::{remote::RadarRemote, FetchError, RadarCache, SourceId};

/// When to poll next. Pure: no clock, no I/O.
///
/// [`PollSchedule::next_delay`] applies these rules in order:
///
/// 1. **Backfill**: the window is short and the last sync hit the per-sync
///    download cap, so the server may hold more: poll again at once (the
///    remote paces its own transfers).
/// 2. **Errors**: after failed polls, back off [`error_backoff`] doubling per
///    consecutive failure, up to [`max_error_backoff`]. Failures right after
///    a resume ([`PollState::resumed`]) start from [`resume_retry`] instead:
///    the network may take a moment to come back after the device sleeps.
/// 3. **Empty**: nothing cached at all: poll every [`empty_interval`].
/// 4. **Expected arrival**: the next scan is expected one cadence after the
///    newest one appeared on the server, plus [`arrival_slack`] (server
///    times are truncated to the minute). Until then, wait, but never less
///    than [`min_recheck_interval`].
/// 5. **Overdue**: poll every [`overdue_interval`] until two cadences late,
///    then every [`stale_interval`] (the radar is probably down).
///
/// The cadence is the median gap between the last
/// [`cadence_window`] scans, clamped to
/// [`min_cadence`]..=[`max_cadence`] ([`default_cadence`] with fewer than
/// two scans). Scan times are used, not server times: they have second
/// resolution.
///
/// [`error_backoff`]: Self::error_backoff
/// [`max_error_backoff`]: Self::max_error_backoff
/// [`resume_retry`]: Self::resume_retry
/// [`empty_interval`]: Self::empty_interval
/// [`arrival_slack`]: Self::arrival_slack
/// [`min_recheck_interval`]: Self::min_recheck_interval
/// [`overdue_interval`]: Self::overdue_interval
/// [`stale_interval`]: Self::stale_interval
/// [`cadence_window`]: Self::cadence_window
/// [`min_cadence`]: Self::min_cadence
/// [`max_cadence`]: Self::max_cadence
/// [`default_cadence`]: Self::default_cadence
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollSchedule {
    /// Fastest assumed scan cadence (TDWRs scan about once a minute).
    pub min_cadence: Duration,
    /// Slowest assumed scan cadence (WSR-88D clear-air VCPs: ~10 min).
    pub max_cadence: Duration,
    /// Cadence assumed with fewer than two scans to measure.
    pub default_cadence: Duration,
    /// Number of newest scans the cadence is measured over.
    pub cadence_window: usize,
    /// Added to the expected arrival to cover minute-truncated server times.
    pub arrival_slack: Duration,
    /// Shortest wait before an expected scan. [`crate::RadarMonitor`] raises
    /// it to the cache's [`crate::CacheConfig::min_recheck_interval`], since
    /// a sync sooner than that would not list the server anyway.
    pub min_recheck_interval: Duration,
    /// Poll interval while a scan is late by less than two cadences.
    pub overdue_interval: Duration,
    /// Poll interval once a scan is later than that.
    pub stale_interval: Duration,
    /// Poll interval with nothing cached.
    pub empty_interval: Duration,
    /// Wait after the first failed poll; doubles per further failure.
    pub error_backoff: Duration,
    /// Longest wait after failures.
    pub max_error_backoff: Duration,
    /// Wait after the first failure following a resume; doubles like
    /// [`PollSchedule::error_backoff`].
    pub resume_retry: Duration,
    /// Resuming polls at once unless the last poll started less than this
    /// long ago; then it polls once this much has passed (or at the
    /// scheduled time, if sooner). Switching apps back and forth polls at
    /// most this often.
    pub resume_gap: Duration,
    /// Close the server connection before waits at least this long (the NWS
    /// server drops sessions idle for 5 minutes).
    pub release_after: Duration,
}

impl Default for PollSchedule {
    fn default() -> Self {
        PollSchedule {
            min_cadence: Duration::from_secs(60),
            max_cadence: Duration::from_secs(12 * 60),
            default_cadence: Duration::from_secs(5 * 60),
            cadence_window: 6,
            arrival_slack: Duration::from_secs(60),
            min_recheck_interval: Duration::from_secs(60),
            overdue_interval: Duration::from_secs(60),
            stale_interval: Duration::from_secs(2 * 60),
            empty_interval: Duration::from_secs(2 * 60),
            error_backoff: Duration::from_secs(60),
            max_error_backoff: Duration::from_secs(10 * 60),
            resume_retry: Duration::from_secs(15),
            resume_gap: Duration::from_secs(20),
            release_after: Duration::from_secs(3 * 60),
        }
    }
}

/// What the last poll left behind, as far as scheduling is concerned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PollState {
    /// Polls that failed in a row (0 after a successful one).
    pub consecutive_errors: u32,
    /// The window is short of frames and the last sync downloaded as many
    /// files as it was allowed to, so the server may have more.
    pub backfill: bool,
    /// The failures (if any) began with the first poll after a resume.
    pub resumed: bool,
}

impl PollSchedule {
    /// How long to wait after a poll at `now` that left `frames` (the
    /// window, oldest scan first) and `state`.
    pub fn next_delay(&self, now: DateTime<Utc>, frames: &[CachedFrame], state: &PollState) -> Duration {
        if state.backfill {
            return Duration::ZERO;
        }
        if state.consecutive_errors > 0 {
            let doublings = (state.consecutive_errors - 1).min(16);
            let first = if state.resumed { self.resume_retry } else { self.error_backoff };
            return first.saturating_mul(1 << doublings).min(self.max_error_backoff);
        }
        let Some(newest) = frames.last() else {
            return self.empty_interval;
        };
        let cadence = self.cadence(frames);
        let expected = newest.ftp_mtime + chrono_duration(cadence + self.arrival_slack);
        if let Ok(wait) = (expected - now).to_std()
            && !wait.is_zero()
        {
            return wait.max(self.min_recheck_interval);
        }
        let overdue = (now - expected).to_std().unwrap_or_default();
        let interval = if overdue < cadence * 2 { self.overdue_interval } else { self.stale_interval };
        interval.max(self.min_recheck_interval)
    }

    /// The scan cadence measured from `frames` (oldest first).
    pub fn cadence(&self, frames: &[CachedFrame]) -> Duration {
        let recent = &frames[frames.len().saturating_sub(self.cadence_window)..];
        let mut gaps: Vec<i64> = recent
            .windows(2)
            .map(|pair| (pair[1].scan_time - pair[0].scan_time).num_seconds())
            .filter(|&gap| gap > 0)
            .collect();
        if gaps.is_empty() {
            return self.default_cadence;
        }
        gaps.sort_unstable();
        let mid = gaps.len() / 2;
        let median = if gaps.len() % 2 == 1 { gaps[mid] } else { (gaps[mid - 1] + gaps[mid]) / 2 };
        Duration::from_secs(median.unsigned_abs()).clamp(self.min_cadence, self.max_cadence)
    }

    /// Whether to close the connection before waiting `delay`.
    pub fn should_release(&self, delay: Duration) -> bool {
        delay >= self.release_after
    }
}

fn chrono_duration(d: Duration) -> chrono::Duration {
    chrono::Duration::from_std(d).unwrap_or(chrono::Duration::MAX)
}

/// What to watch and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorConfig {
    /// Newest scans to keep synced; capped at the cache's
    /// [`crate::CacheConfig::max_frames_per_product`].
    pub frame_count: usize,
    pub schedule: PollSchedule,
}

impl Default for MonitorConfig {
    /// 12 frames, default schedule.
    fn default() -> Self {
        MonitorConfig { frame_count: 12, schedule: PollSchedule::default() }
    }
}

/// The window after a poll (or, first, straight from the cache).
#[derive(Debug, Clone)]
pub struct MonitorUpdate {
    /// Up to `frame_count` newest scans, oldest first.
    pub frames: Vec<CachedFrame>,
    /// Files downloaded by this poll.
    pub new_frames: usize,
    /// When the server was last listed for this source, if ever.
    pub listed_at: Option<DateTime<Utc>>,
    /// When the next poll is due.
    pub next_check: DateTime<Utc>,
    /// The server could not be reached; `frames` came from the cache.
    pub offline: bool,
    /// Problems during this poll.
    pub errors: Vec<String>,
    /// The most serious kind among [`MonitorUpdate::errors`], if any.
    pub error_kind: Option<FetchErrorKind>,
    /// How the server was last listed for this source, if it has been by
    /// this monitor.
    pub via: Option<Via>,
    /// The server has no files for this source and none are cached
    /// ([`crate::FetchError::NoFrames`]): an empty directory.
    pub no_frames: bool,
}

#[cfg(not(target_arch = "wasm32"))]
/// A background thread keeping a source's newest scans synced.
///
/// Stops when [`RadarMonitor::stop`]ped or dropped, or when the update
/// callback returns [`ControlFlow::Break`]; it closes the server connection
/// as it stops. [`RadarMonitor::set_paused`] holds the schedule while the
/// app is out of sight.
pub struct RadarMonitor {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Shared {
    control: Mutex<Control>,
    wake: Condvar,
    max_frames: usize,
}

#[cfg(not(target_arch = "wasm32"))]
struct Control {
    stop: bool,
    /// Something changed (poll requested, window resized): poll now.
    woken: bool,
    /// No scheduled polls ([`RadarMonitor::set_paused`]).
    paused: bool,
    /// Unpaused since the worker last looked.
    resumed: bool,
    frame_count: usize,
}

#[cfg(not(target_arch = "wasm32"))]
impl Shared {
    fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, change: impl FnOnce(&mut Control)) {
        change(&mut self.control());
        self.wake.notify_all();
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl RadarMonitor {
    /// Starts watching `source`. `on_update` runs on the monitor thread:
    /// first with the cached window (no network), then after every poll.
    pub fn start<R: RadarRemote + 'static>(
        cache: Arc<RadarCache<R>>,
        source: SourceId,
        config: MonitorConfig,
        on_update: impl FnMut(MonitorUpdate) -> ControlFlow<()> + Send + 'static,
    ) -> RadarMonitor {
        let max_frames = cache.config().max_frames_per_product.max(1);
        let shared = Arc::new(Shared {
            control: Mutex::new(Control {
                stop: false,
                woken: false,
                paused: false,
                resumed: false,
                frame_count: config.frame_count.clamp(1, max_frames),
            }),
            wake: Condvar::new(),
            max_frames,
        });
        let mut schedule = config.schedule;
        schedule.min_recheck_interval = schedule.min_recheck_interval.max(cache.config().min_recheck_interval);
        // The source in the name tells the watches apart in a profile.
        let name = format!("darxen-monitor {source}");
        let worker = Worker { cache, source, schedule, shared: Arc::clone(&shared), on_update, via: None };
        let thread = thread::Builder::new()
            .name(name)
            .spawn(move || worker.run())
            .expect("spawning the monitor thread");
        RadarMonitor { shared, thread: Some(thread) }
    }

    /// Polls now instead of waiting for the schedule.
    pub fn poll_now(&self) {
        self.shared.update(|c| c.woken = true);
    }

    /// Pauses or resumes the schedule: for an app out of sight, or a device
    /// asleep. A poll in progress finishes; after that, only [`poll_now`]
    /// and [`set_frame_count`] poll, and the server connection is closed.
    /// Resuming polls at once (catching up on the scans missed), unless the
    /// last poll was under [`PollSchedule::resume_gap`] ago, and restarts
    /// the error backoff from [`PollSchedule::resume_retry`].
    ///
    /// [`poll_now`]: Self::poll_now
    /// [`set_frame_count`]: Self::set_frame_count
    pub fn set_paused(&self, paused: bool) {
        self.shared.update(|c| {
            c.resumed |= c.paused && !paused;
            c.paused = paused;
        });
    }

    /// Resizes the window (capped like [`MonitorConfig::frame_count`]) and
    /// polls: growing it backfills, shrinking it trims the next update.
    pub fn set_frame_count(&self, frame_count: usize) {
        let frame_count = frame_count.clamp(1, self.shared.max_frames);
        self.shared.update(|c| {
            c.frame_count = frame_count;
            c.woken = true;
        });
    }

    /// The current window size.
    pub fn frame_count(&self) -> usize {
        self.shared.control().frame_count
    }

    /// Stops the thread and waits for it (a poll in progress finishes the
    /// downloads it has begun first).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.shared.update(|c| c.stop = true);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for RadarMonitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct Worker<R: RadarRemote, F> {
    cache: Arc<RadarCache<R>>,
    source: SourceId,
    schedule: PollSchedule,
    shared: Arc<Shared>,
    on_update: F,
    via: Option<Via>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<R, F> Worker<R, F>
where
    R: RadarRemote,
    F: FnMut(MonitorUpdate) -> ControlFlow<()>,
{
    fn run(mut self) {
        self.watch();
        self.cache.release_remote();
    }

    fn watch(&mut self) {
        if self.emit_cached().is_break() {
            return;
        }
        let mut state = PollState::default();
        // The window the last poll synced. The first poll may take a fresh
        // enough cache as it is, as a quick restart should.
        let mut synced_count = self.shared.control().frame_count;
        loop {
            let frame_count = {
                let mut control = self.shared.control();
                if control.stop {
                    return;
                }
                control.woken = false;
                control.frame_count
            };

            // Waits count from the start of the poll, so `next_check` holds
            // however long the downloads took.
            let started = Instant::now();
            let now = self.cache.now();
            // Backfilling or a grown window: the cache can't tell from its
            // own files whether the window is complete, so list.
            let relist = state.backfill || frame_count > synced_count;
            synced_count = frame_count;
            let mut span = darxen_perf::span("fetch", "monitor.poll").with("source", &self.source).with("relist", relist);
            let Some((update, next_state)) = self.poll(now, frame_count, relist, state) else {
                return;
            };
            span.arg("new_frames", update.new_frames);
            span.arg("next_check_s", (update.next_check - now).num_seconds());
            drop(span);
            state = next_state;
            state.resumed &= state.consecutive_errors > 0;
            let delay = (update.next_check - now).to_std().unwrap_or_default();
            if (self.on_update)(update).is_break() {
                return;
            }
            if self.schedule.should_release(delay) {
                self.cache.release_remote();
            }
            // A replayed event's clock may run faster than real time.
            match self.wait_until(started + crate::replay::real_duration(delay), now) {
                Wake::Stop => return,
                Wake::Poll { resumed: false } => {}
                Wake::Poll { resumed: true } => state = PollState { consecutive_errors: 0, resumed: true, ..state },
            }
        }
    }

    /// The first update: whatever is cached, without touching the network.
    fn emit_cached(&mut self) -> ControlFlow<()> {
        let frame_count = self.shared.control().frame_count;
        let _span = darxen_perf::span("fetch", "monitor.emit_cached").with("source", &self.source);
        let (frames, errors, error_kind) = match self.cache.cached_frames(&self.source) {
            Ok(frames) => (newest(frames, frame_count), Vec::new(), None),
            Err(e) => (Vec::new(), vec![e.to_string()], Some(e.kind())),
        };
        (self.on_update)(MonitorUpdate {
            frames,
            new_frames: 0,
            listed_at: self.cache.disk().last_checked(&self.source),
            next_check: self.cache.now(),
            offline: false,
            errors,
            error_kind,
            via: None,
            no_frames: false,
        })
    }

    /// Syncs and builds the update. Once the newest scan is downloaded and
    /// older ones are still to come, an interim update goes out first, so a
    /// new source shows its newest scan without waiting for the backfill.
    /// `None` when the listener asked to stop.
    fn poll(
        &mut self,
        now: DateTime<Utc>,
        frame_count: usize,
        relist: bool,
        state: PollState,
    ) -> Option<(MonitorUpdate, PollState)> {
        let max_files = self.cache.config().max_files_per_sync;
        let cache = Arc::clone(&self.cache);
        let on_update = &mut self.on_update;
        let via = self.via;
        let stopped = AtomicBool::new(false);
        // Stopped, it leaves the connections to what is shown now.
        let wanted = || !stopped.load(Ordering::Relaxed) && !self.shared.control().stop;
        let progress = |so_far: &[CachedFrame]| {
            let interim = MonitorUpdate {
                frames: so_far.to_vec(),
                new_frames: 1,
                listed_at: Some(now),
                // Still downloading: the next check is under way.
                next_check: now,
                offline: false,
                errors: Vec::new(),
                error_kind: None,
                via,
                no_frames: false,
            };
            stopped.store(on_update(interim).is_break(), Ordering::Relaxed);
        };
        let synced = cache.sync_with_progress(&self.source, frame_count, relist, progress, wanted);
        if stopped.into_inner() {
            return None;
        }
        let no_frames = matches!(synced, Err(FetchError::NoFrames(_)));
        let (frames, new_frames, listed, offline, failed, errors, error_kind) = match synced {
            Ok(report) => {
                if report.via.is_some() {
                    self.via = report.via;
                }
                // Without a listing but with errors, the server was unreachable.
                let offline = !report.listed && !report.errors.is_empty();
                let failed = offline || (report.downloaded == 0 && report.errors.iter().any(is_remote_error));
                let errors = report.errors.iter().map(ToString::to_string).collect();
                let kind = worst_kind(&report.errors);
                (report.frames, report.downloaded, report.listed.then_some(report.downloaded), offline, failed, errors, kind)
            }
            Err(e) => (Vec::new(), 0, None, false, true, vec![e.to_string()], Some(e.kind())),
        };
        let next_state = PollState {
            consecutive_errors: if failed { state.consecutive_errors.saturating_add(1) } else { 0 },
            resumed: state.resumed,
            backfill: match listed {
                // Stop once a listed sync comes back under the cap: the
                // server has nothing more, however short the window is.
                Some(downloaded) => !failed && frames.len() < frame_count && downloaded >= max_files.max(1),
                None => false,
            },
        };
        let delay = self.schedule.next_delay(now, &frames, &next_state);
        let update = MonitorUpdate {
            frames,
            new_frames,
            listed_at: if listed.is_some() { Some(now) } else { self.cache.disk().last_checked(&self.source) },
            next_check: now + chrono_duration(delay),
            offline,
            errors,
            error_kind,
            via: self.via,
            no_frames,
        };
        Some((update, next_state))
    }

    /// Sleeps until `deadline`, or while paused until resumed. Returns
    /// early when woken for a poll. A resume moves `deadline` up to
    /// [`PollSchedule::resume_gap`] after `last_poll`.
    fn wait_until(&self, mut deadline: Instant, last_poll: DateTime<Utc>) -> Wake {
        let mut control = self.shared.control();
        let mut resumed = false;
        let mut released = false;
        loop {
            if control.stop {
                return Wake::Stop;
            }
            if control.resumed {
                control.resumed = false;
                resumed = true;
                let since = (self.cache.now() - last_poll).to_std().unwrap_or_default();
                let gap = self.schedule.resume_gap.saturating_sub(since);
                deadline = deadline.min(Instant::now() + crate::replay::real_duration(gap));
            }
            if control.woken {
                return Wake::Poll { resumed };
            }
            if control.paused {
                if !released {
                    // A paused wait may last hours: don't hold a session
                    // the server will drop.
                    released = true;
                    drop(control);
                    self.cache.release_remote();
                    control = self.shared.control();
                    continue;
                }
                control = self.shared.wake.wait(control).unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else {
                return Wake::Poll { resumed };
            };
            control = self.shared.wake.wait_timeout(control, remaining).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// Why [`Worker::wait_until`] returned.
enum Wake {
    /// Poll; `resumed` when unpaused during the wait.
    Poll { resumed: bool },
    Stop,
}

#[cfg(not(target_arch = "wasm32"))]
fn newest(mut frames: Vec<CachedFrame>, count: usize) -> Vec<CachedFrame> {
    frames.drain(..frames.len().saturating_sub(count));
    frames
}

#[cfg(not(target_arch = "wasm32"))]
/// The most serious kind among `errors` (see [`FetchErrorKind`]'s order).
fn worst_kind(errors: &[FetchError]) -> Option<FetchErrorKind> {
    errors.iter().map(FetchError::kind).max()
}

#[cfg(not(target_arch = "wasm32"))]
fn is_remote_error(e: &FetchError) -> bool {
    matches!(e, FetchError::Remote { .. } | FetchError::Missing { .. })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    /// Frames scanned every `gap` seconds, the newest at `newest_scan`, each
    /// listed on the server 30 s after its scan, truncated to the minute.
    fn frames(count: usize, gap: i64, newest_scan: &str) -> Vec<CachedFrame> {
        let newest = at(newest_scan);
        (0..count)
            .rev()
            .map(|i| {
                let scan_time = newest - chrono::Duration::seconds(gap * i as i64);
                let listed = scan_time + chrono::Duration::seconds(30);
                let ftp_mtime = DateTime::from_timestamp(listed.timestamp() / 60 * 60, 0).unwrap();
                CachedFrame { path: PathBuf::from(format!("f{i}")), scan_time, ftp_mtime, seq: i as u16, size_bytes: 1 }
            })
            .collect()
    }

    const OK: PollState = PollState { consecutive_errors: 0, backfill: false, resumed: false };
    const MIN: u64 = 60;

    fn secs(d: Duration) -> u64 {
        d.as_secs()
    }

    #[test]
    fn the_worst_error_kind_wins() {
        let remote = || FetchError::Remote { op: "LIST", message: "timed out".into() };
        let missing = || FetchError::Missing { op: "RETR", file: "sn.0001".into() };
        let bad = || FetchError::InvalidFrame { source_id: "KTBW".into(), file: "sn.0002".into(), reason: "x".into() };
        let io = || FetchError::Io { path: PathBuf::from("/c"), source: std::io::Error::other("full") };
        assert_eq!(worst_kind(&[]), None);
        assert_eq!(worst_kind(&[missing()]), Some(FetchErrorKind::Missing));
        assert_eq!(worst_kind(&[missing(), bad()]), Some(FetchErrorKind::BadData));
        assert_eq!(worst_kind(&[bad(), remote(), missing()]), Some(FetchErrorKind::Unreachable));
        assert_eq!(worst_kind(&[remote(), io(), bad()]), Some(FetchErrorKind::Storage));
    }

    #[test]
    fn backfill_polls_immediately_until_the_server_runs_dry() {
        let s = PollSchedule::default();
        let window = frames(5, 300, "2026-11-17T19:00:00Z");
        let now = at("2026-11-17T19:01:00Z");
        let filling = PollState { backfill: true, ..OK };
        assert_eq!(s.next_delay(now, &window, &filling), Duration::ZERO);
        // A short ring: the sync came back under the cap, so `backfill` is
        // false even though the window is still short: back to the cadence.
        assert!(s.next_delay(now, &window, &OK) >= Duration::from_secs(MIN));
        // Backfill wins over everything, even an empty window.
        assert_eq!(s.next_delay(now, &[], &filling), Duration::ZERO);
    }

    #[test]
    fn errors_back_off_exponentially_up_to_the_cap() {
        let s = PollSchedule::default();
        let window = frames(6, 300, "2026-11-17T19:00:00Z");
        let now = at("2026-11-17T19:01:00Z");
        let delays: Vec<u64> = (1..=6)
            .map(|n| secs(s.next_delay(now, &window, &PollState { consecutive_errors: n, ..OK })))
            .collect();
        assert_eq!(delays, [60, 120, 240, 480, 600, 600]);
        let huge = PollState { consecutive_errors: u32::MAX, ..OK };
        assert_eq!(s.next_delay(now, &window, &huge), s.max_error_backoff);

        // Failures right after a resume retry sooner, then join the ladder.
        let resumed: Vec<u64> = (1..=7)
            .map(|n| secs(s.next_delay(now, &window, &PollState { consecutive_errors: n, resumed: true, ..OK })))
            .collect();
        assert_eq!(resumed, [15, 30, 60, 120, 240, 480, 600]);
    }

    #[test]
    fn cadence_is_the_clamped_median_scan_gap() {
        let s = PollSchedule::default();
        assert_eq!(secs(s.cadence(&frames(8, 63, "2026-11-17T19:00:00Z"))), 63, "TDWR, ~1 min");
        assert_eq!(secs(s.cadence(&frames(8, 20, "2026-11-17T19:00:00Z"))), MIN, "floor");
        assert_eq!(secs(s.cadence(&frames(8, 1200, "2026-11-17T19:00:00Z"))), 12 * MIN, "ceiling");
        assert_eq!(s.cadence(&frames(1, 300, "2026-11-17T19:00:00Z")), s.default_cadence);
        assert_eq!(s.cadence(&[]), s.default_cadence);

        // One missed scan (a 10-min gap among 5-min ones) does not move the median.
        let mut window = frames(6, 300, "2026-11-17T19:00:00Z");
        window.remove(2);
        assert_eq!(secs(s.cadence(&window)), 300);
        // Only the newest `cadence_window` scans count.
        let mut mixed = frames(10, 600, "2026-11-17T18:00:00Z");
        mixed.extend(frames(6, 300, "2026-11-17T19:00:00Z"));
        assert_eq!(secs(s.cadence(&mixed)), 300);
    }

    #[test]
    fn waits_for_the_next_scan_at_each_cadence() {
        let s = PollSchedule::default();
        // (scan gap, expected wait just after the newest scan was listed)
        for (gap, label) in [(63, "TDWR"), (300, "precip VCP"), (600, "clear air")] {
            let window = frames(6, gap, "2026-11-17T19:00:00Z");
            let newest = window.last().unwrap().ftp_mtime;
            let now = newest + chrono::Duration::seconds(5);
            let expected = gap.clamp(60, 720) as u64 + 60 - 5;
            assert_eq!(secs(s.next_delay(now, &window, &OK)), expected.max(MIN), "{label}");
        }
    }

    #[test]
    fn waits_never_drop_below_the_recheck_interval() {
        let s = PollSchedule { min_recheck_interval: Duration::from_secs(90), ..PollSchedule::default() };
        let window = frames(6, 300, "2026-11-17T19:00:00Z");
        let newest = window.last().unwrap().ftp_mtime;
        // 10 s before the expected arrival: still waits the full 90 s.
        let now = newest + chrono::Duration::seconds(300 + 60 - 10);
        assert_eq!(secs(s.next_delay(now, &window, &OK)), 90);
        // Overdue polling is floored too.
        let late = newest + chrono::Duration::seconds(300 + 60 + 30);
        assert_eq!(secs(s.next_delay(late, &window, &OK)), 90);
    }

    #[test]
    fn overdue_scans_are_polled_every_minute_then_every_two() {
        let s = PollSchedule::default();
        let window = frames(6, 300, "2026-11-17T19:00:00Z");
        let expected = window.last().unwrap().ftp_mtime + chrono::Duration::seconds(300 + 60);
        let after = |secs: i64| expected + chrono::Duration::seconds(secs);
        assert_eq!(secs(s.next_delay(after(0), &window, &OK)), MIN);
        assert_eq!(secs(s.next_delay(after(9 * 60), &window, &OK)), MIN, "under two cadences late");
        assert_eq!(secs(s.next_delay(after(10 * 60), &window, &OK)), 2 * MIN, "stale");
        assert_eq!(secs(s.next_delay(after(5 * 3600), &window, &OK)), 2 * MIN);
    }

    #[test]
    fn an_empty_cache_polls_every_two_minutes() {
        let s = PollSchedule::default();
        assert_eq!(secs(s.next_delay(at("2026-11-17T19:00:00Z"), &[], &OK)), 2 * MIN);
    }

    #[test]
    fn the_connection_is_released_only_before_long_waits() {
        let s = PollSchedule::default();
        assert!(!s.should_release(Duration::from_secs(63)), "TDWR polls keep it warm");
        assert!(!s.should_release(Duration::from_secs(179)));
        assert!(s.should_release(Duration::from_secs(180)));
        assert!(s.should_release(Duration::from_secs(5 * 60)), "WSR-88D polls drop it");

        // A 1-min TDWR cadence keeps the next wait under `release_after`; a
        // 5-min one does not.
        let tdwr = frames(6, 63, "2026-11-17T19:00:00Z");
        let now = tdwr.last().unwrap().ftp_mtime + chrono::Duration::seconds(5);
        assert!(!s.should_release(s.next_delay(now, &tdwr, &OK)));
        let wsr = frames(6, 300, "2026-11-17T19:00:00Z");
        let now = wsr.last().unwrap().ftp_mtime + chrono::Duration::seconds(5);
        assert!(s.should_release(s.next_delay(now, &wsr, &OK)));
    }
}
