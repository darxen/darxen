//! `FallbackRemote` over two `FakeRemote`s and a test clock.

use std::sync::{Arc, Mutex};

use darxen_fetch::{
    chrono::{DateTime, Duration, Utc},
    listing::{RingListing, SiteDir},
    remote::{Backend, FakeRemote, FallbackConfig, FallbackRemote, RadarRemote, Transport, Via},
    CachedFrame, FetchError, ProductSpec, SourceId,
};

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// A remote that counts every call, even ones that fail.
#[derive(Clone)]
struct Counting {
    inner: FakeRemote,
    lists: Arc<Mutex<usize>>,
    retrs: Arc<Mutex<usize>>,
}

impl Counting {
    fn new() -> Self {
        Counting { inner: FakeRemote::new(), lists: Arc::default(), retrs: Arc::default() }
    }
    fn lists(&self) -> usize {
        *self.lists.lock().unwrap()
    }
    fn retrs(&self) -> usize {
        *self.retrs.lock().unwrap()
    }
}

impl RadarRemote for Counting {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        *self.lists.lock().unwrap() += 1;
        self.inner.list(source, now)
    }
    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        *self.retrs.lock().unwrap() += 1;
        self.inner.retrieve(source, seq)
    }
    fn list_sites(&mut self, product: &ProductSpec, now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        *self.lists.lock().unwrap() += 1;
        self.inner.list_sites(product, now)
    }
    fn release(&mut self) {
        self.inner.release();
    }
    fn transport(&self, source: &SourceId) -> Option<Via> {
        self.inner.transport(source)
    }
}

struct Setup {
    primary: Counting,
    backup: Counting,
    remote: FallbackRemote<Counting, Counting>,
    clock: Arc<Mutex<DateTime<Utc>>>,
    source: SourceId,
}

impl Setup {
    /// Both servers hold the same four scans, 5 min apart, the newest at
    /// `newest`; the clock is at `now`.
    fn new(newest: &str, now: &str) -> Self {
        let (primary, backup) = (Counting::new(), Counting::new());
        let source = SourceId::new("KTBW", "N0Q").unwrap();
        for i in (0..4).rev() {
            let mtime = at(newest) - Duration::minutes(5 * i);
            primary.inner.push(&source, vec![i as u8], mtime);
            backup.inner.push(&source, vec![i as u8], mtime);
        }
        let clock = Arc::new(Mutex::new(at(now)));
        let c = Arc::clone(&clock);
        let remote = FallbackRemote::new(primary.clone(), backup.clone(), FallbackConfig::default())
            .with_clock(Arc::new(move || *c.lock().unwrap()));
        Setup { primary, backup, remote, clock, source }
    }

    fn now(&self) -> DateTime<Utc> {
        *self.clock.lock().unwrap()
    }

    fn advance(&self, minutes: i64) {
        *self.clock.lock().unwrap() += Duration::minutes(minutes);
    }

    fn list(&mut self) -> RingListing {
        let now = self.now();
        self.remote.list(&self.source, now).expect("a listing")
    }
}

#[test]
fn a_healthy_primary_never_touches_the_backup() {
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    let listing = s.list();
    let seq = listing.newest().unwrap().seq;
    assert_eq!(s.remote.retrieve(&s.source, seq).unwrap(), vec![0]);
    assert_eq!((s.backup.lists(), s.backup.retrs()), (0, 0));
    assert_eq!((s.primary.lists(), s.primary.retrs()), (1, 1));
    assert_eq!(s.remote.active_backend(), Backend::Primary);
    assert_eq!(s.remote.transport(&s.source), Some(Via { transport: Transport::Fake, fallback: false }));
}

#[test]
fn an_offline_primary_is_skipped_for_a_doubling_backoff() {
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    s.primary.inner.set_offline(true);
    assert_eq!(s.list().newest_first.len(), 4, "from the backup");
    assert_eq!((s.primary.lists(), s.backup.lists()), (1, 1));
    assert_eq!(s.remote.active_backend(), Backend::Backup);
    assert_eq!(s.remote.transport(&s.source).map(|v| v.fallback), Some(true));
    assert!(s.remote.primary_error().unwrap().contains("offline"));

    // Not retried for 5 min.
    s.advance(4);
    s.list();
    assert_eq!((s.primary.lists(), s.backup.lists()), (1, 2));
    // Retried at 5 min; still down: 10 min this time.
    s.advance(1);
    s.list();
    assert_eq!(s.primary.lists(), 2);
    s.advance(9);
    s.list();
    assert_eq!(s.primary.lists(), 2);
    s.advance(1);
    s.primary.inner.set_offline(false);
    s.list();
    assert_eq!(s.primary.lists(), 3);
    assert_eq!(s.remote.active_backend(), Backend::Primary, "back, and the backoff reset");
    assert_eq!(s.backup.lists(), 4);

    // The next failure is 5 min again.
    s.primary.inner.set_offline(true);
    s.list();
    s.advance(5);
    s.list();
    assert_eq!(s.primary.lists(), 5);
}

#[test]
fn a_lagging_primary_listing_gives_way_to_the_backup() {
    // The primary stopped updating 30 min ago; the backup has a newer scan.
    let mut s = Setup::new("2026-11-25T17:30:00Z", "2026-11-25T18:01:00Z");
    s.backup.inner.push(&s.source, vec![9], at("2026-11-25T18:00:00Z"));
    let listing = s.list();
    assert_eq!(listing.newest().unwrap().mtime, at("2026-11-25T18:00:00Z"));
    assert_eq!(s.remote.active_backend(), Backend::Backup, "marked down");
    let seq = listing.newest().unwrap().seq;
    assert_eq!(s.remote.retrieve(&s.source, seq).unwrap(), vec![9], "downloaded from the backup");
    assert_eq!(s.primary.retrs(), 0);
}

#[test]
fn a_quiet_radar_checks_the_backup_once_per_half_hour() {
    // Both 30 min old and equal: the radar is quiet.
    let mut s = Setup::new("2026-11-25T17:30:00Z", "2026-11-25T18:01:00Z");
    s.list();
    assert_eq!(s.backup.lists(), 1);
    assert_eq!(s.remote.active_backend(), Backend::Primary);
    for _ in 0..5 {
        s.advance(5);
        s.list();
    }
    assert_eq!(s.backup.lists(), 1, "not again within 30 min");
    assert_eq!(s.primary.lists(), 6);

    // The primary's newest changes (still stale): checked again.
    s.primary.inner.push(&s.source, vec![7], at("2026-11-25T17:35:00Z"));
    s.backup.inner.push(&s.source, vec![7], at("2026-11-25T17:35:00Z"));
    s.list();
    assert_eq!(s.backup.lists(), 2);
    // And after 30 min with no change.
    s.advance(29);
    s.list();
    assert_eq!(s.backup.lists(), 2);
    s.advance(1);
    s.list();
    assert_eq!(s.backup.lists(), 3);
}

#[test]
fn an_empty_primary_listing_is_checked_against_the_backup() {
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    let other = SourceId::new("KTBW", "N0U").unwrap();
    s.backup.inner.push(&other, vec![5], at("2026-11-25T18:00:00Z"));
    let now = s.now();
    let listing = s.remote.list(&other, now).unwrap();
    assert_eq!(listing.newest_first.len(), 1, "the backup has the ring");
    assert_eq!(s.backup.lists(), 1);
    assert_eq!(s.remote.active_backend(), Backend::Backup, "the primary lags: down");

    // Empty on both (the site lacks the product): checked once, then left
    // alone, the primary staying in use.
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    let none = SourceId::new("KTBW", "N0C").unwrap();
    s.remote.list(&none, now).unwrap();
    s.remote.list(&none, now).unwrap();
    assert_eq!((s.primary.lists(), s.backup.lists()), (2, 1));
    assert_eq!(s.remote.active_backend(), Backend::Primary);
}

#[test]
fn an_old_status_ring_is_not_checked_against_the_backup() {
    // A notice from last month is the newest: that is normal for these.
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    let notices = SourceId::with_product("KTBW", ProductSpec::free_text()).unwrap();
    s.primary.inner.push(&notices, vec![1], at("2026-10-05T12:05:00Z"));
    let now = s.now();
    assert_eq!(s.remote.list(&notices, now).unwrap().newest_first.len(), 1);
    assert_eq!(s.backup.lists(), 0);
}

#[test]
fn the_outage_index_falls_back_to_the_backup() {
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    let sites = vec![SiteDir { site: "KDGX".into(), mtime: at("2026-11-25T17:05:00Z") }];
    s.primary.inner.set_sites(&ProductSpec::free_text(), sites.clone());
    s.backup.inner.set_sites(&ProductSpec::free_text(), sites.clone());
    let now = s.now();
    assert_eq!(s.remote.list_sites(&ProductSpec::free_text(), now).unwrap(), sites);
    assert_eq!((s.primary.lists(), s.backup.lists()), (1, 0));
    s.primary.inner.set_offline(true);
    assert_eq!(s.remote.list_sites(&ProductSpec::free_text(), now).unwrap(), sites);
    assert_eq!((s.primary.lists(), s.backup.lists()), (2, 1));
    assert_eq!(s.remote.active_backend(), Backend::Backup);
}

#[test]
fn a_primary_download_failure_is_retried_on_the_backup_but_missing_is_not() {
    let mut s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    let seq = s.list().newest().unwrap().seq;

    assert!(matches!(s.remote.retrieve(&s.source, 200), Err(FetchError::Missing { .. })));
    assert_eq!(s.backup.retrs(), 0, "no retry for a missing file");
    assert_eq!(s.remote.active_backend(), Backend::Primary);

    s.primary.inner.set_offline(true);
    assert_eq!(s.remote.retrieve(&s.source, seq).unwrap(), vec![0]);
    assert_eq!((s.primary.retrs(), s.backup.retrs()), (2, 1));
    assert_eq!(s.remote.active_backend(), Backend::Backup);
}

#[test]
fn one_failure_while_others_are_answered_is_not_an_outage() {
    let s = Setup::new("2026-11-25T18:00:00Z", "2026-11-25T18:02:00Z");
    // The same fallback, whose primary makes another request while a
    // listing of `slow` is out, then fails that listing.
    #[derive(Clone)]
    struct Primary(Counting, SourceId, Arc<Mutex<Option<FallbackRemote<Primary, Counting>>>>);
    impl RadarRemote for Primary {
        fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
            if *source != self.1 {
                return self.0.list(source, now);
            }
            let beside = self.2.lock().unwrap().take();
            if let Some(mut beside) = beside {
                beside.list(&SourceId::new("KTBW", "N0Q").unwrap(), now)?;
            }
            Err(FetchError::Remote { op: "LIST", message: "timed out".into() })
        }
        fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
            self.0.retrieve(source, seq)
        }
        fn release(&mut self) {}
    }
    let slow = SourceId::new("KTBW", "N0S").unwrap();
    s.backup.inner.push(&slow, vec![7], s.now());
    let beside = Arc::new(Mutex::new(None));
    let primary = Primary(s.primary.clone(), slow.clone(), Arc::clone(&beside));
    let now = s.now();
    let mut remote = FallbackRemote::new(primary, s.backup.clone(), FallbackConfig::default()).with_clock(Arc::new(move || now));

    *beside.lock().unwrap() = Some(remote.clone());
    assert_eq!(remote.list(&slow, now).unwrap().newest_first.len(), 1, "from the backup");
    assert_eq!(remote.active_backend(), Backend::Primary, "it answered the other one");

    remote.list(&slow, now).unwrap();
    assert_eq!(remote.active_backend(), Backend::Backup, "nothing answered: down");
}

#[test]
fn frames_cached_over_ftp_match_https_listings() {
    let frame = CachedFrame {
        path: "x".into(),
        scan_time: at("2026-11-25T18:00:00Z"),
        ftp_mtime: at("2026-11-25T18:03:00Z"),
        seq: 12,
        size_bytes: 95_000,
    };
    let entry = |size, mtime| darxen_fetch::listing::RingEntry { seq: 12, size, mtime };
    assert!(frame.is_download_of(&entry(Some(95_000), at("2026-11-25T18:03:00Z"))), "FTP");
    assert!(!frame.is_download_of(&entry(Some(94_000), at("2026-11-25T18:03:00Z"))));
    assert!(frame.is_download_of(&entry(None, at("2026-11-25T18:03:00Z"))), "HTTPS: no size");
    assert!(!frame.is_download_of(&entry(None, at("2026-11-25T18:08:00Z"))), "rewritten");
}
