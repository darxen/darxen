//! [`RadarCache`]: the disk cache in front of a [`RadarRemote`].

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use chrono::{DateTime, Utc};

use crate::{
    cache::{default_cache_dir, CachedFrame, DiskCache},
    remote::{ArchiveRemote, AwsLevel3Remote, NwsRemote, RadarRemote, RoutedRemote, Via},
    replay,
    FetchError, SourceId,
};

/// Source of the current time (tests substitute a fixed clock).
pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Cache location and how much to fetch and keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheConfig {
    /// Cache root; frames live under `<root>/level3/…`.
    pub root: PathBuf,
    /// Don't list the server again for a product checked more recently than
    /// this, if enough frames are cached.
    pub min_recheck_interval: Duration,
    /// Most files downloaded by one [`RadarCache::sync`].
    pub max_files_per_sync: usize,
    /// Frames kept per site and product; older ones are deleted.
    pub max_frames_per_product: usize,
}

impl CacheConfig {
    /// Defaults (60 s recheck, 15 files per sync, 60 frames kept) at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        CacheConfig {
            root: root.into(),
            min_recheck_interval: Duration::from_secs(60),
            max_files_per_sync: 15,
            max_frames_per_product: 60,
        }
    }
}

impl Default for CacheConfig {
    /// Defaults at [`default_cache_dir`].
    fn default() -> Self {
        Self::new(default_cache_dir())
    }
}

/// What a [`RadarCache::sync`] found.
#[derive(Debug, Default)]
pub struct SyncReport {
    /// Up to the requested number of the newest frames, oldest first.
    pub frames: Vec<CachedFrame>,
    /// Whether the server was listed (false when the cache was fresh enough
    /// or the server could not be reached).
    pub listed: bool,
    /// Files downloaded.
    pub downloaded: usize,
    /// Problems that did not stop the sync: an unreachable server (the
    /// frames are then from the cache), failed or invalid downloads.
    pub errors: Vec<FetchError>,
    /// How the server was listed, when it was.
    pub via: Option<Via>,
}

/// Level III frames from a remote ring, kept on disk.
///
/// All methods take `&self`; syncs are serialised, so one cache never makes
/// parallel requests.
pub struct RadarCache<R: RadarRemote = NwsRemote> {
    disk: DiskCache,
    config: CacheConfig,
    remote: Mutex<R>,
    clock: Clock,
    /// [`RadarCache::forgetting_future`].
    forgets_future: bool,
}

/// Any remote, chosen at run time ([`RadarCache::auto`]).
pub type AnyRemote = Box<dyn RadarRemote>;

impl RadarCache<AnyRemote> {
    /// The replayed archive event when there is one ([`replay::event`]),
    /// with its own cache under `<root>/archive/<slug>`; otherwise live, as
    /// [`RadarCache::live`].
    pub fn auto(config: CacheConfig) -> Self {
        match replay::event() {
            Some(event) => {
                let root = config.root.join("archive").join(&event.slug);
                Self::new(CacheConfig { root, ..config }, Box::new(ArchiveRemote::new(event.clone()))).forgetting_future()
            }
            None => Self::new(config, Box::new(live_remote())),
        }
    }
}

/// The live remote: super resolution from the AWS bucket
/// ([`AwsLevel3Remote`], or `DARXEN_AWS_L3_BASE`), everything else from
/// tgftp ([`NwsRemote::shared`]).
pub type LiveRemote = RoutedRemote<NwsRemote, AwsLevel3Remote>;

fn live_remote() -> LiveRemote {
    RoutedRemote { nws: NwsRemote::shared(), aws: AwsLevel3Remote::from_env() }
}

impl RadarCache<LiveRemote> {
    /// A cache in front of the live servers: tgftp, and the AWS bucket for
    /// super resolution (see [`LiveRemote`]).
    pub fn live(config: CacheConfig) -> Self {
        Self::new(config, live_remote())
    }
}

impl RadarCache<NwsRemote> {
    /// A cache in front of `tgftp.nws.noaa.gov`, over HTTPS with FTP as the
    /// fallback, sharing the process-wide remote ([`NwsRemote::shared`]).
    pub fn nws(config: CacheConfig) -> Self {
        Self::new(config, NwsRemote::shared())
    }
}

impl<R: RadarRemote> RadarCache<R> {
    pub fn new(config: CacheConfig, remote: R) -> Self {
        RadarCache {
            disk: DiskCache::new(&config.root),
            config,
            remote: Mutex::new(remote),
            clock: Arc::new(replay::now),
            forgets_future: false,
        }
    }

    /// Deletes cached frames scanned after the clock's now before each sync,
    /// as a replay's cache must ([`RadarCache::auto`]).
    pub fn forgetting_future(mut self) -> Self {
        self.forgets_future = true;
        self
    }

    /// Uses `clock` instead of the system time.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn config(&self) -> &CacheConfig {
        &self.config
    }

    pub fn disk(&self) -> &DiskCache {
        &self.disk
    }

    /// The current time, by this cache's [`Clock`].
    pub fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    /// Closes the remote's connection (see [`RadarRemote::release`]). Waits
    /// for a sync in progress to finish first.
    pub fn release_remote(&self) {
        self.remote.lock().unwrap_or_else(PoisonError::into_inner).release();
    }

    /// The newest cached frame, without touching the network.
    pub fn latest_cached(&self, source: &SourceId) -> Result<Option<CachedFrame>, FetchError> {
        if self.forgets_future {
            return Ok(self.cached_frames(source)?.pop());
        }
        self.disk.latest(source)
    }

    /// Every cached frame, oldest first, without touching the network. A
    /// replay ([`Self::forgetting_future`]) leaves out the scans after its
    /// clock, which its next sync deletes.
    pub fn cached_frames(&self, source: &SourceId) -> Result<Vec<CachedFrame>, FetchError> {
        let mut frames = self.disk.frames(source)?;
        if self.forgets_future {
            let now = self.now();
            frames.retain(|f| f.scan_time <= now);
        }
        Ok(frames)
    }

    /// The newest frame: from the cache if it was checked within
    /// [`CacheConfig::min_recheck_interval`] or the server is unreachable,
    /// otherwise after downloading it if it is new.
    pub fn fetch_latest(&self, source: &SourceId) -> Result<CachedFrame, FetchError> {
        let mut report = self.sync(source, 1)?;
        report.frames.pop().ok_or_else(|| FetchError::NoFrames(source.to_string()))
    }

    /// Brings the newest `count` frames into the cache (at most
    /// [`CacheConfig::max_files_per_sync`] downloads; frames already cached
    /// are never downloaded again) and returns them, oldest first.
    ///
    /// `count` is capped at [`CacheConfig::max_frames_per_product`].
    /// Fails only when nothing at all can be returned.
    pub fn sync(&self, source: &SourceId, count: usize) -> Result<SyncReport, FetchError> {
        self.sync_with_progress(source, count, false, |_| {})
    }

    /// [`RadarCache::sync`], calling `progress` with the newest scan alone
    /// when it had to be downloaded and older ones are about to follow (a
    /// cold start or a new site): a view can show it while the rest of the
    /// window backfills. Not called when one download (or none) does it.
    ///
    /// `relist` lists the server even if it was checked within
    /// [`CacheConfig::min_recheck_interval`]: enough cached frames don't
    /// mean the window is complete (some may be days old), so a caller
    /// still backfilling, or that just grew its window, must look.
    pub fn sync_with_progress(
        &self,
        source: &SourceId,
        count: usize,
        relist: bool,
        mut progress: impl FnMut(&[CachedFrame]),
    ) -> Result<SyncReport, FetchError> {
        let count = count.clamp(1, self.config.max_frames_per_product.max(1));
        let mut span = darxen_perf::span("fetch", "sync").with("source", source).with("count", count).with("relist", relist);
        let lock_wait = darxen_perf::span("fetch", "remote.lock");
        let mut remote = self.remote.lock().unwrap_or_else(PoisonError::into_inner);
        drop(lock_wait);
        let now = (self.clock)();
        // A replay's cache can hold the event's later scans, from a run
        // that stopped later on (live, nothing is newer than now).
        if self.forgets_future {
            self.disk.forget_after(source, now)?;
        }
        let cached = self.disk.frames(source)?;
        let newest_cached = |n: usize| cached[cached.len().saturating_sub(n)..].to_vec();

        let recently_checked = !relist && self.disk.last_checked(source).is_some_and(|checked| {
            let age = now.signed_duration_since(checked);
            age >= chrono::Duration::zero()
                && age.to_std().is_ok_and(|age| age < self.config.min_recheck_interval)
        });
        span.arg("cached", cached.len());
        span.arg("recently_checked", recently_checked);
        if recently_checked && cached.len() >= count {
            return Ok(SyncReport { frames: newest_cached(count), ..Default::default() });
        }

        let listing = match remote.list(source, now) {
            Ok(listing) => listing,
            Err(e) if !cached.is_empty() => {
                return Ok(SyncReport { frames: newest_cached(count), errors: vec![e], ..Default::default() });
            }
            Err(e) => return Err(e),
        };
        self.disk.mark_checked(source, now)?;

        let mut report = SyncReport { listed: true, via: remote.transport(source), ..Default::default() };
        let mut attempts = 0;
        for entry in listing.newest_first.iter().take(count) {
            if let Some(frame) = cached.iter().find(|f| f.is_download_of(entry)) {
                report.frames.push(frame.clone());
                continue;
            }
            if attempts == self.config.max_files_per_sync {
                break; // the rest are older; leave them for a later sync
            }
            // The newest scan was just downloaded (nothing newer was
            // cached) and older ones follow: hand it out now.
            if attempts == 1 && report.downloaded == 1 && report.frames.len() == 1 {
                let mut so_far = report.frames.clone();
                so_far.sort_by_key(|f| (f.scan_time, f.ftp_mtime, f.seq));
                progress(&so_far);
            }
            attempts += 1;
            match remote.retrieve(source, entry.seq) {
                Ok(bytes) => match self.disk.store(source, entry, &bytes) {
                    Ok(frame) => {
                        report.downloaded += 1;
                        report.frames.push(frame);
                    }
                    Err(e) => report.errors.push(e),
                },
                Err(e) => {
                    report.errors.push(e);
                    break; // the server is struggling; don't press on
                }
            }
        }
        drop(remote);
        span.arg("listed", true);
        span.arg("downloaded", report.downloaded);

        if report.downloaded > 0 {
            self.disk.prune(source, self.config.max_frames_per_product)?;
        }
        report.frames.sort_by_key(|f| (f.scan_time, f.ftp_mtime, f.seq));
        report.frames.dedup_by(|a, b| a.path == b.path);
        if report.frames.is_empty() {
            if !cached.is_empty() {
                report.frames = newest_cached(count);
            } else if let Some(e) = report.errors.pop() {
                return Err(e);
            } else {
                return Err(FetchError::NoFrames(source.to_string()));
            }
        }
        Ok(report)
    }
}
