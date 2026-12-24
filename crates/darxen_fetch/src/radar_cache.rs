//! [`RadarCache`]: the disk cache in front of a [`RadarRemote`].

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, PoisonError,
    },
    thread,
    time::Duration,
};

use chrono::{DateTime, Utc};

use crate::{
    cache::{default_cache_dir, CachedFrame, DiskCache},
    lane::{Lane, Priority},
    listing::RingEntry,
    remote::{ArchiveRemote, AwsLevel3Remote, NwsRemote, RadarRemote, Via, AWS_REQUESTS},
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
/// 6 requests at once to each live server, with room kept for listings and
/// newest scans before older ones, of which one source fetches up to
/// [`BACKFILLS_PER_SOURCE`] at once; syncs of one source are serialised
/// whole, so nothing is downloaded twice.
pub struct RadarCache<R: RadarRemote = NwsRemote> {
    disk: DiskCache,
    config: CacheConfig,
    /// tgftp (or the only remote), then the super-resolution server when it
    /// is another one ([`RadarCache::routed`]).
    lanes: Vec<Lane<R>>,
    /// Held through a source's sync, one lock per source.
    syncing: Mutex<HashMap<SourceId, Arc<Mutex<LastSync>>>>,
    clock: Clock,
    /// [`RadarCache::forgetting_future`].
    forgets_future: bool,
}

/// What a source's next sync must know of its last.
#[derive(Debug, Default)]
struct LastSync {
    /// It was no longer wanted before its window was complete, so the next
    /// one lists however recent the last check is.
    cut_short: bool,
}

/// Older scans one source downloads at once, where the server takes several
/// requests: a loop fills sooner, and others still get a turn.
const BACKFILLS_PER_SOURCE: usize = 3;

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
        let aws = AwsLevel3Remote::from_env();
        let aws = (0..AWS_REQUESTS).map(|_| Box::new(aws.clone()) as AnyRemote).collect();
        Self::over(config, vec![Lane::pool(nws), Lane::pool(aws)])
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

    fn sync_lock(&self, source: &SourceId) -> Arc<Mutex<LastSync>> {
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
        self.sync_with_progress(source, count, false, |_| {}, || true)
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
    ///
    /// Once `wanted` says no (the view has gone elsewhere), no further older
    /// scan is asked for: what is on its way is kept, and the rest is left
    /// for the source's next sync.
    pub fn sync_with_progress(
        &self,
        source: &SourceId,
        count: usize,
        relist: bool,
        mut progress: impl FnMut(&[CachedFrame]),
        wanted: impl Fn() -> bool + Sync,
    ) -> Result<SyncReport, FetchError> {
        let count = count.clamp(1, self.config.max_frames_per_product.max(1));
        let mut span = darxen_perf::span("fetch", "sync").with("source", source).with("count", count).with("relist", relist);
        let sync_lock = self.sync_lock(source);
        let mut last_sync = sync_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let relist = relist || last_sync.cut_short;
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
        let mut missing = Vec::new();
        for entry in listing.newest_first.iter().take(count) {
            if let Some(frame) = cached.iter().find(|f| f.is_download_of(entry)) {
                report.frames.push(frame.clone());
            } else if missing.len() == self.config.max_files_per_sync {
                break; // the rest are older; leave them for a later sync
            } else {
                missing.push(entry);
            }
        }
        let mut older = &missing[..];
        // The ring's newest scan goes first and alone: it is what the view
        // waits for, and worth holding another source's backfill up for.
        if let Some((&newest, rest)) = missing.split_first()
            && listing.newest_first.first() == Some(newest)
        {
            older = rest;
            match self.download(lane, Priority::Newest, source, newest) {
                Ok(frame) => {
                    // Nothing newer was cached, and older ones follow: hand
                    // it out now.
                    if rest.first().copied() == listing.newest_first.get(1) && !rest.is_empty() {
                        progress(std::slice::from_ref(&frame));
                    }
                    report.downloaded += 1;
                    report.frames.push(frame);
                }
                Err(e) => {
                    if !matches!(e, FetchError::InvalidFrame { .. } | FetchError::Io { .. }) {
                        older = &[]; // the server is struggling; don't press on
                    }
                    report.errors.push(e);
                }
            }
        }
        last_sync.cut_short = false;
        for result in self.backfill(lane, source, older, &wanted, &mut last_sync.cut_short) {
            match result {
                Ok(frame) => {
                    report.downloaded += 1;
                    report.frames.push(frame);
                }
                Err(e) => report.errors.push(e),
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

    /// Fetches one file into the cache. The remote is held for the request
    /// alone, not while the file is written.
    fn download(&self, lane: &Lane<R>, priority: Priority, source: &SourceId, entry: &RingEntry) -> Result<CachedFrame, FetchError> {
        let bytes = lane.acquire(priority).retrieve(source, entry.seq)?;
        self.disk.store(source, entry, &bytes)
    }

    /// Downloads `entries`, up to [`BACKFILLS_PER_SOURCE`] at once and in
    /// their order. Stops asking for more once the server fails one, or once
    /// `wanted` says no, which sets `cut_short`.
    fn backfill(
        &self,
        lane: &Lane<R>,
        source: &SourceId,
        entries: &[&RingEntry],
        wanted: &(impl Fn() -> bool + Sync),
        cut_short: &mut bool,
    ) -> Vec<Result<CachedFrame, FetchError>> {
        let next = AtomicUsize::new(0);
        let (failed, unwanted) = (AtomicBool::new(false), AtomicBool::new(false));
        let work = || {
            let mut results = Vec::new();
            while !failed.load(Ordering::Relaxed)
                && let Some(entry) = entries.get(next.fetch_add(1, Ordering::Relaxed))
            {
                if !wanted() {
                    unwanted.store(true, Ordering::Relaxed);
                    break;
                }
                let result = self.download(lane, Priority::Backfill, source, entry);
                if matches!(result, Err(FetchError::Remote { .. } | FetchError::Missing { .. })) {
                    failed.store(true, Ordering::Relaxed); // the server is struggling; don't press on
                }
                results.push(result);
            }
            results
        };
        let at_once = BACKFILLS_PER_SOURCE.min(lane.backfills()).min(entries.len());
        let results = thread::scope(|scope| {
            let helpers: Vec<_> = (1..at_once)
                .map(|_| thread::Builder::new().name(format!("darxen-backfill {source}")).spawn_scoped(scope, work))
                .collect();
            let mut results = work();
            // One that couldn't start leaves its share to the others.
            for helper in helpers.into_iter().flatten() {
                results.extend(helper.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
            }
            results
        });
        *cut_short = unwanted.into_inner();
        results
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use darxen_core::radar::wmo;

    use super::*;
    use crate::{listing::RingListing, remote::FakeRemote};

    /// A server whose older scans each take a moment, counting those out at
    /// once.
    #[derive(Clone)]
    struct Slow {
        ring: FakeRemote,
        out: Arc<AtomicUsize>,
        most: Arc<AtomicUsize>,
    }

    impl RadarRemote for Slow {
        fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
            self.ring.list(source, now)
        }

        fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
            let out = self.out.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(out, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(30));
            self.out.fetch_sub(1, Ordering::SeqCst);
            self.ring.retrieve(source, seq)
        }

        fn max_requests(&self) -> usize {
            self.ring.max_requests()
        }

        fn release(&mut self) {}
    }

    /// Eight scans, five minutes apart, behind six handles that may make
    /// `max_requests` requests at once.
    fn setup(dir: &tempfile::TempDir, max_requests: usize) -> (RadarCache<Slow>, Slow, SourceId) {
        let source = SourceId::new("KTBW", "N0Q").unwrap();
        let ring = FakeRemote::new();
        ring.set_max_requests(max_requests);
        let sample = include_bytes!("../../darxen_core/tests/fixtures/p94r0-sample.sn");
        let message = sample.len() - wmo::frame(sample).unwrap().message.len();
        let start = DateTime::parse_from_rfc3339("2026-12-23T12:00:00Z").unwrap().with_timezone(&Utc);
        for i in 0..8 {
            let scan = start + TimeDelta::minutes(5 * i);
            let mut bytes = sample.to_vec();
            // PDB HW21 (days since 1969-12-31) and HW22–23 (seconds).
            let (days, seconds) = (scan.timestamp() / 86_400 + 1, scan.timestamp() % 86_400);
            bytes[message + 40..message + 42].copy_from_slice(&(days as u16).to_be_bytes());
            bytes[message + 42..message + 46].copy_from_slice(&(seconds as u32).to_be_bytes());
            ring.push(&source, bytes, scan);
        }
        let remote = Slow { ring, out: Arc::default(), most: Arc::default() };
        let cache = RadarCache::over(CacheConfig::new(dir.path()), vec![Lane::pool(vec![remote.clone(); 6])])
            .with_clock(Arc::new(move || start + TimeDelta::minutes(36)));
        (cache, remote, source)
    }

    fn seqs(report: &SyncReport) -> Vec<u16> {
        report.frames.iter().map(|f| f.seq).collect()
    }

    #[test]
    fn older_scans_download_a_few_at_once_after_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let (cache, remote, source) = setup(&dir, 6);
        let mut first = Vec::new();
        let progress = |frames: &[CachedFrame]| {
            assert_eq!(remote.most.load(Ordering::SeqCst), 1, "the newest goes alone");
            first = frames.iter().map(|f| f.seq).collect();
        };
        let report = cache.sync_with_progress(&source, 8, false, progress, || true).unwrap();
        assert_eq!(first, [7]);
        assert_eq!(remote.most.load(Ordering::SeqCst), BACKFILLS_PER_SOURCE);
        assert_eq!((report.downloaded, remote.ring.retr_count()), (8, 8));
        assert_eq!(seqs(&report), [0, 1, 2, 3, 4, 5, 6, 7], "oldest first");
    }

    #[test]
    fn one_request_at_a_time_over_a_transport_with_one() {
        let dir = tempfile::tempdir().unwrap();
        let (cache, remote, source) = setup(&dir, 1); // as on FTP
        assert_eq!(cache.sync(&source, 8).unwrap().downloaded, 8);
        assert_eq!(remote.most.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_backfill_no_longer_wanted_stops_and_the_next_sync_completes_it() {
        let dir = tempfile::tempdir().unwrap();
        let (cache, remote, source) = setup(&dir, 6);
        let wanted = || remote.ring.retr_count() < 2;
        let report = cache.sync_with_progress(&source, 8, false, |_| {}, wanted).unwrap();
        assert!(report.downloaded < 8 && report.errors.is_empty(), "{report:?}");

        // Fewer frames than are cached, and checked just now: it lists all
        // the same, since the window may have holes.
        let report = cache.sync(&source, 2).unwrap();
        assert!(report.listed);
        assert!(!cache.sync(&source, 2).unwrap().listed, "only once");
        assert_eq!(cache.sync(&source, 8).unwrap().frames.len(), 8);
        assert_eq!(remote.ring.retr_count(), 8, "none twice");
    }

    #[test]
    fn a_failing_server_is_not_pressed() {
        let dir = tempfile::tempdir().unwrap();
        let (cache, remote, source) = setup(&dir, 6);
        let offline = |_: &[CachedFrame]| remote.ring.set_offline(true);
        let report = cache.sync_with_progress(&source, 8, false, offline, || true).unwrap();
        assert_eq!(seqs(&report), [7]);
        assert!((1..=BACKFILLS_PER_SOURCE).contains(&report.errors.len()), "{:?}", report.errors);
    }
}
