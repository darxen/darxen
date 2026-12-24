//! [`RadarCache`]: the disk cache in front of a [`RadarRemote`].

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use chrono::{DateTime, Utc};

use crate::{
    cache::{default_cache_dir, CachedFrame, DiskCache},
    lane::{Lane, Priority},
    remote::{ArchiveRemote, AwsLevel3Remote, NwsRemote, RadarRemote, Via},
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
/// All methods take `&self`. Sources sync beside each other, up to
/// [`NWS_REQUESTS`] requests at once to tgftp and one to the others, with
/// room kept for listings and newest scans before older ones; syncs of one
/// source are serialised whole, so nothing is downloaded twice.
pub struct RadarCache<R: RadarRemote = NwsRemote> {
    disk: DiskCache,
    config: CacheConfig,
    /// tgftp (or the only remote), then the super-resolution server when it
    /// is another one ([`RadarCache::routed`]).
    lanes: Vec<Lane<R>>,
    /// Held through a source's sync, one lock per source.
    syncing: Mutex<HashMap<SourceId, Arc<Mutex<()>>>>,
    clock: Clock,
    /// [`RadarCache::forgetting_future`].
    forgets_future: bool,
}

/// Requests a cache makes at once to tgftp over HTTPS: fewer than
/// [`crate::remote::HttpsConfig::max_requests`], which leaves the rest for
/// the outage notices and radar status.
const NWS_REQUESTS: usize = 6;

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
            None => Self::live(config),
        }
    }

    /// A cache in front of the live servers: super resolution from the AWS
    /// bucket ([`AwsLevel3Remote`], or `DARXEN_AWS_L3_BASE`), everything else
    /// from tgftp ([`NwsRemote::shared`]).
    pub fn live(config: CacheConfig) -> Self {
        let nws = (0..NWS_REQUESTS).map(|_| Box::new(NwsRemote::shared()) as AnyRemote).collect();
        Self::over(config, vec![Lane::pool(nws), Lane::new(Box::new(AwsLevel3Remote::from_env()))])
    }
}

impl RadarCache<NwsRemote> {
    /// A cache in front of `tgftp.nws.noaa.gov`, over HTTPS with FTP as the
    /// fallback, sharing the process-wide remote ([`NwsRemote::shared`]).
    pub fn nws(config: CacheConfig) -> Self {
        Self::over(config, vec![Lane::pool(vec![NwsRemote::shared(); NWS_REQUESTS])])
    }
}

impl<R: RadarRemote> RadarCache<R> {
    pub fn new(config: CacheConfig, remote: R) -> Self {
        Self::over(config, vec![Lane::new(remote)])
    }

    /// Super resolution ([`crate::ProductSpec::is_high_res`]) from
    /// `high_res`, everything else from `standard`. The two don't wait for
    /// each other. One cache in front of both keeps each source apart, so HD
    /// and standard frames never mix.
    pub fn routed(config: CacheConfig, standard: R, high_res: R) -> Self {
        Self::over(config, vec![Lane::new(standard), Lane::new(high_res)])
    }

    fn over(config: CacheConfig, lanes: Vec<Lane<R>>) -> Self {
        RadarCache {
            disk: DiskCache::new(&config.root),
            config,
            lanes,
            syncing: Mutex::default(),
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

    /// Closes the servers' connections (see [`RadarRemote::release`]), but
    /// not one another source's sync is using.
    pub fn release_remote(&self) {
        for lane in &self.lanes {
            lane.release();
        }
    }

    fn lane(&self, source: &SourceId) -> &Lane<R> {
        match self.lanes.get(1) {
            Some(high_res) if source.product().is_high_res() => high_res,
            _ => &self.lanes[0],
        }
    }

    fn sync_lock(&self, source: &SourceId) -> Arc<Mutex<()>> {
        let mut syncing = self.syncing.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(syncing.entry(source.clone()).or_default())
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
        let sync_lock = self.sync_lock(source);
        let _syncing = sync_lock.lock().unwrap_or_else(PoisonError::into_inner);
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

        let lane = self.lane(source);
        let _in_use = lane.enter();
        let (listing, via) = {
            let mut remote = lane.acquire(Priority::Newest);
            let listing = remote.list(source, now);
            (listing, remote.transport(source))
        };
        let listing = match listing {
            Ok(listing) => listing,
            Err(e) if !cached.is_empty() => {
                return Ok(SyncReport { frames: newest_cached(count), errors: vec![e], ..Default::default() });
            }
            Err(e) => return Err(e),
        };
        self.disk.mark_checked(source, now)?;

        let mut report = SyncReport { listed: true, via, ..Default::default() };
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
            // Only the ring's newest scan, not cached yet, is worth holding
            // another source's backfill up for.
            let priority = if report.frames.is_empty() && attempts == 1 { Priority::Newest } else { Priority::Backfill };
            let retrieved = lane.acquire(priority).retrieve(source, entry.seq);
            match retrieved {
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
