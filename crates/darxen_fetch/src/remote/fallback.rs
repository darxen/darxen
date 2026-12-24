//! [`FallbackRemote`]: a preferred transport with a backup, per request.
//!
//! [`NwsRemote`] is HTTPS (fast, but an unofficial endpoint that has been
//! seen behind HTTP auth) backed by FTP (slow, but the documented service).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

use chrono::{DateTime, Utc};

use super::{FtpRemote, HttpsRemote, RadarRemote, Via};
use crate::{
    listing::{RingListing, SiteDir},
    Clock, FetchError, ProductSpec, SourceId,
};

/// HTTPS first, FTP when HTTPS fails or lags.
pub type NwsRemote = FallbackRemote<HttpsRemote, FtpRemote>;

impl NwsRemote {
    /// The process-wide remote over [`HttpsRemote::shared`] and
    /// [`FtpRemote::shared`]. `DARXEN_TRANSPORT=https|ftp` uses only that
    /// one (read once; `auto`, the default, falls back).
    pub fn shared() -> Self {
        static SHARED: OnceLock<NwsRemote> = OnceLock::new();
        SHARED
            .get_or_init(|| {
                let mode = match std::env::var("DARXEN_TRANSPORT").unwrap_or_default().trim().to_ascii_lowercase().as_str()
                {
                    "https" => TransportMode::PrimaryOnly,
                    "ftp" => TransportMode::BackupOnly,
                    _ => TransportMode::Auto,
                };
                FallbackRemote::new(
                    HttpsRemote::shared(),
                    FtpRemote::shared(),
                    FallbackConfig { mode, ..FallbackConfig::default() },
                )
            })
            .clone()
    }
}

/// Which of the two remotes to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransportMode {
    /// The primary, falling back to the backup.
    #[default]
    Auto,
    PrimaryOnly,
    BackupOnly,
}

/// One of the two remotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Primary,
    Backup,
}

/// When to give up on the primary, and for how long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackConfig {
    pub mode: TransportMode,
    /// A primary listing whose newest file is older than this may be lagging
    /// behind the backup: the backup is listed to check. 20 min, as the
    /// app's "No recent scans" note.
    pub stale_after: Duration,
    /// After a check found both equally stale (a quiet radar), don't check
    /// the backup again for this long unless the primary's newest changes.
    pub stale_recheck: Duration,
    /// How long the primary is skipped after its first failure; doubles per
    /// failure in a row, up to [`max_backoff`](Self::max_backoff).
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for FallbackConfig {
    /// Auto; 20 min stale, 30 min recheck, 5 min backoff doubling to 30.
    fn default() -> Self {
        FallbackConfig {
            mode: TransportMode::Auto,
            stale_after: Duration::from_secs(20 * 60),
            stale_recheck: Duration::from_secs(30 * 60),
            initial_backoff: Duration::from_secs(5 * 60),
            max_backoff: Duration::from_secs(30 * 60),
        }
    }
}

/// Tries the primary remote and falls back to the backup, per request:
///
/// * **Listing**: from the backup while the primary is down. Otherwise from
///   the primary; a [`FetchError::Remote`] marks it down (5 min, doubling to
///   30 min while it keeps failing; reset by a good primary listing) and the
///   backup lists instead. A primary listing that is empty or whose newest
///   file is older than [`FallbackConfig::stale_after`] is checked once
///   against the backup: a strictly newer backup means the primary lags
///   (marked down, the backup's listing returned); otherwise the radar is
///   just quiet, and the backup is not asked again for
///   [`FallbackConfig::stale_recheck`] unless the primary's newest changes.
/// * **Downloads**: from whichever listed the source last. A primary
///   transport error marks it down and retries once on the backup (frames
///   are identified by slot and minute on both). [`FetchError::Missing`] is
///   returned as is.
///
/// * **One slow request is not an outage**: requests run beside each other,
///   so a primary error only marks it down when it answered nothing else
///   while that request was out. Otherwise the backup serves that one.
///
/// Clones share their state (and, for the NWS remotes, their connections).
#[derive(Clone)]
pub struct FallbackRemote<P, B> {
    primary: P,
    backup: B,
    config: FallbackConfig,
    clock: Clock,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    down_until: Option<DateTime<Utc>>,
    /// The next down period.
    backoff: Option<Duration>,
    /// The last primary error, while it is down.
    last_error: Option<String>,
    /// Requests the primary has answered.
    answers: u64,
    sources: HashMap<SourceId, SourceState>,
}

struct SourceState {
    listed_by: Backend,
    /// The primary's newest file when the backup last confirmed it, and when.
    verified_stale: Option<(Option<DateTime<Utc>>, DateTime<Utc>)>,
}

impl<P: RadarRemote, B: RadarRemote> FallbackRemote<P, B> {
    pub fn new(primary: P, backup: B, config: FallbackConfig) -> Self {
        FallbackRemote { primary, backup, config, clock: Arc::new(crate::replay::now), state: Arc::default() }
    }

    /// Uses `clock` instead of the system time (for the backoff).
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn config(&self) -> &FallbackConfig {
        &self.config
    }

    /// The backend new requests go to: the backup while the primary is down.
    pub fn active_backend(&self) -> Backend {
        match self.config.mode {
            TransportMode::PrimaryOnly => Backend::Primary,
            TransportMode::BackupOnly => Backend::Backup,
            TransportMode::Auto if self.primary_down((self.clock)()) => Backend::Backup,
            TransportMode::Auto => Backend::Primary,
        }
    }

    /// Why the primary is down, while it is.
    pub fn primary_error(&self) -> Option<String> {
        let state = self.state();
        state.down_until.is_some_and(|t| t > (self.clock)()).then(|| state.last_error.clone()).flatten()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn primary_down(&self, now: DateTime<Utc>) -> bool {
        self.state().down_until.is_some_and(|t| t > now)
    }

    /// The primary's answers so far, for [`Self::failed`].
    fn answers(&self) -> u64 {
        self.state().answers
    }

    fn answered(&self) {
        self.state().answers += 1;
    }

    /// A primary request, begun at `answers`, failed: marks it down unless
    /// it answered others meanwhile.
    fn failed(&self, answers: u64, now: DateTime<Utc>, why: &str) {
        if self.answers() == answers {
            self.mark_down(now, why);
        }
    }

    fn mark_down(&self, now: DateTime<Utc>, why: &str) {
        let mut state = self.state();
        if state.down_until.is_some_and(|t| t > now) {
            return; // several requests failed together: one outage
        }
        let backoff = state.backoff.unwrap_or(self.config.initial_backoff);
        if state.down_until.is_none_or(|t| t <= now) && state.last_error.is_none() {
            eprintln!("darxen_fetch: HTTPS unavailable, using FTP for {} min: {why}", backoff.as_secs() / 60);
        }
        state.down_until = Some(now + chrono::Duration::from_std(backoff).unwrap_or(chrono::Duration::MAX));
        state.backoff = Some((backoff * 2).min(self.config.max_backoff));
        state.last_error = Some(why.to_owned());
    }

    fn primary_ok(&self) {
        let mut state = self.state();
        state.down_until = None;
        state.backoff = None;
        state.last_error = None;
    }

    fn listed(&self, source: &SourceId, by: Backend) {
        let mut state = self.state();
        match state.sources.get_mut(source) {
            Some(s) => s.listed_by = by,
            None => {
                state.sources.insert(source.clone(), SourceState { listed_by: by, verified_stale: None });
            }
        }
    }

    fn list_backup(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let listing = self.backup.list(source, now)?;
        self.listed(source, Backend::Backup);
        Ok(listing)
    }

    /// Whether the backup recently confirmed the primary's `newest`.
    fn recently_verified(&self, source: &SourceId, newest: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
        let recheck = chrono::Duration::from_std(self.config.stale_recheck).unwrap_or(chrono::Duration::MAX);
        self.state()
            .sources
            .get(source)
            .and_then(|s| s.verified_stale)
            .is_some_and(|(seen, at)| seen == newest && now - at < recheck)
    }
}

impl<P: RadarRemote, B: RadarRemote> RadarRemote for FallbackRemote<P, B> {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        match self.config.mode {
            TransportMode::BackupOnly => return self.list_backup(source, now),
            TransportMode::PrimaryOnly => {
                let listing = self.primary.list(source, now)?;
                self.listed(source, Backend::Primary);
                return Ok(listing);
            }
            TransportMode::Auto => {}
        }
        let clock_now = (self.clock)();
        if self.primary_down(clock_now) {
            return self.list_backup(source, now);
        }
        let answers = self.answers();
        let listing = match self.primary.list(source, now) {
            Ok(listing) => {
                self.answered();
                listing
            }
            Err(e) => {
                self.failed(answers, clock_now, &e.to_string());
                return self.list_backup(source, now);
            }
        };
        let newest = listing.newest().map(|e| e.mtime);
        let stale_after = chrono::Duration::from_std(self.config.stale_after).unwrap_or(chrono::Duration::MAX);
        // Status rings (outage notices, hourly status) are written rarely:
        // an old newest file there is no sign the primary lags.
        let stale = !source.product().is_status() && newest.is_none_or(|t| t < now - stale_after);
        if stale && !self.recently_verified(source, newest, now) {
            // Is the primary lagging, or is the radar quiet? Ask the backup once.
            if let Ok(backup) = self.backup.list(source, now) {
                let backup_newest = backup.newest().map(|e| e.mtime);
                if backup_newest > newest {
                    self.mark_down(clock_now, "its listing lags behind FTP's");
                    self.listed(source, Backend::Backup);
                    return Ok(backup);
                }
            }
            self.listed(source, Backend::Primary);
            if let Some(s) = self.state().sources.get_mut(source) {
                s.verified_stale = Some((newest, now));
            }
        } else {
            self.listed(source, Backend::Primary);
        }
        self.primary_ok();
        Ok(listing)
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let backend = match self.config.mode {
            TransportMode::PrimaryOnly => return self.primary.retrieve(source, seq),
            TransportMode::BackupOnly => return self.backup.retrieve(source, seq),
            TransportMode::Auto => {
                let listed_by = self.state().sources.get(source).map(|s| s.listed_by);
                listed_by.unwrap_or_else(|| self.active_backend())
            }
        };
        if backend == Backend::Backup {
            return self.backup.retrieve(source, seq);
        }
        let answers = self.answers();
        match self.primary.retrieve(source, seq) {
            Err(error @ FetchError::Remote { .. }) => {
                self.failed(answers, (self.clock)(), &error.to_string());
                self.listed(source, Backend::Backup);
                self.backup.retrieve(source, seq)
            }
            other => {
                self.answered();
                other
            }
        }
    }

    fn list_sites(&mut self, product: &ProductSpec, now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        match self.config.mode {
            TransportMode::BackupOnly => return self.backup.list_sites(product, now),
            TransportMode::PrimaryOnly => return self.primary.list_sites(product, now),
            TransportMode::Auto => {}
        }
        let clock_now = (self.clock)();
        if self.primary_down(clock_now) {
            return self.backup.list_sites(product, now);
        }
        let answers = self.answers();
        match self.primary.list_sites(product, now) {
            Err(e @ FetchError::Remote { .. }) => {
                self.failed(answers, clock_now, &e.to_string());
                self.backup.list_sites(product, now)
            }
            other => {
                self.answered();
                other
            }
        }
    }

    /// The active backend's: FTP has one session for everyone.
    fn max_requests(&self) -> usize {
        match self.active_backend() {
            Backend::Primary => self.primary.max_requests(),
            Backend::Backup => self.backup.max_requests(),
        }
    }

    fn release(&mut self) {
        self.primary.release();
        self.backup.release();
    }

    fn transport(&self, source: &SourceId) -> Option<Via> {
        let listed_by = self.state().sources.get(source).map(|s| s.listed_by)?;
        match listed_by {
            Backend::Primary => self.primary.transport(source),
            Backend::Backup => self
                .backup
                .transport(source)
                .map(|via| Via { fallback: self.config.mode == TransportMode::Auto, ..via }),
        }
    }
}
