//! [`ArchiveRemote`]: an archived event's directory served as if it were
//! tgftp at the simulated time.
//!
//! A source's tgftp directory (`DS.p94r0`) is found in the event by the
//! catalogue's alias (`N0Q`). Each listing is a synthetic ring of the
//! newest [`RING_SIZE`] files whose volume scan started at or before `now`:
//! slots numbered in time order, each modified a minute after its archive
//! time (about the real publishing lag).
//!
//! **Equivalent products.** The archive has N0Q/N0U (94/99) up to mid-2022
//! and the super-resolution N0B/N0G (153/154) after, at every tilt. A
//! request for one is served from the other when the event has only that,
//! and the frame validator accepts the pair ([`crate::codes_equivalent`]),
//! so base reflectivity and velocity work whatever the era.

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::PathBuf,
    sync::Arc,
};

use chrono::{DateTime, Utc};
use darxen_core::radar::{parse_headers, wmo};

use super::{RadarRemote, Transport, Via};
use crate::{
    archive::{parse_file_name, EXTENSION},
    listing::{RingEntry, RingListing, RING_SIZE},
    replay::ReplayEvent,
    FetchError, ProductSpec, SourceId,
};

/// One archived file, by its scan time.
#[derive(Debug, Clone)]
struct Indexed {
    path: PathBuf,
    /// The volume scan start, from the product header (the archive time
    /// when the header can't be read).
    scan: DateTime<Utc>,
    /// The archive key's time.
    archived: DateTime<Utc>,
    size: u64,
}

/// Serves `<event>/<SITE>/<PRODUCT>/*.l3` as rings.
pub struct ArchiveRemote {
    event: Arc<ReplayEvent>,
    /// Each `(site, archive product)` directory, sorted by scan time.
    index: HashMap<(String, String), Arc<Vec<Indexed>>>,
    /// The files of each source's last listing, by slot.
    listed: HashMap<SourceId, HashMap<u16, PathBuf>>,
}

/// The publishing lag added to an archive time for a file's modification time.
const PUBLISH_LAG_SECS: i64 = 60;

impl ArchiveRemote {
    pub fn new(event: ReplayEvent) -> Self {
        ArchiveRemote { event: Arc::new(event), index: HashMap::new(), listed: HashMap::new() }
    }

    pub fn event(&self) -> &ReplayEvent {
        &self.event
    }

    /// The archive product names for `product`, in preference order: its
    /// alias (or its directory name), then the equivalent product's.
    pub fn archive_names(product: &ProductSpec) -> Vec<String> {
        let own = product.alias().map_or_else(|| product.name().to_ascii_uppercase(), str::to_owned);
        let mut names = vec![own.clone()];
        if let Some(other) = equivalent_alias(&own) {
            names.push(other);
        }
        names
    }

    fn files(&mut self, site: &str, product: &str) -> Arc<Vec<Indexed>> {
        let key = (site.to_owned(), product.to_owned());
        if let Some(files) = self.index.get(&key) {
            return Arc::clone(files);
        }
        let files = Arc::new(index_dir(&self.event.dir.join(site).join(product)));
        // An empty directory may still be filling (a fetch in progress):
        // only a found one is kept.
        if !files.is_empty() {
            self.index.insert(key, Arc::clone(&files));
        }
        files
    }
}

/// `N0B` for `N0Q` and back, `N1G` for `N1U` and back.
pub fn equivalent_alias(alias: &str) -> Option<String> {
    let bytes = alias.as_bytes();
    if bytes.len() != 3 || bytes[0] != b'N' {
        return None;
    }
    let swap = match bytes[2] {
        b'Q' => 'B',
        b'B' => 'Q',
        b'U' => 'G',
        b'G' => 'U',
        _ => return None,
    };
    Some(format!("{}{swap}", &alias[..2]))
}

/// The `.l3` files of `dir`, oldest scan first.
fn index_dir(dir: &std::path::Path) -> Vec<Indexed> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<Indexed> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(&format!(".{EXTENSION}")) {
                return None;
            }
            let (_, _, archived) = parse_file_name(&name)?;
            let path = e.path();
            let size = e.metadata().ok()?.len();
            let scan = scan_time(&path).unwrap_or(archived);
            Some(Indexed { path, scan, archived, size })
        })
        .collect();
    files.sort_by_key(|f| (f.scan, f.archived));
    files
}

/// The volume scan start in a product's headers (read from its first 4 KB).
fn scan_time(path: &std::path::Path) -> Option<DateTime<Utc>> {
    let mut head = vec![0; 4096];
    let n = fs::File::open(path).ok()?.read(&mut head).ok()?;
    head.truncate(n);
    let framed = wmo::frame(&head).ok()?;
    let (_, description) = parse_headers(framed.message).ok()?;
    description.volume_scan_timestamp()
}

impl RadarRemote for ArchiveRemote {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let site = source.site().to_ascii_uppercase();
        if !self.event.has_site(&site) {
            return Err(FetchError::Remote {
                op: "LIST",
                message: format!("{site}: not in archive event {}", self.event.slug),
            });
        }
        let files = Self::archive_names(source.product())
            .iter()
            .map(|name| self.files(&site, name))
            .find(|files| !files.is_empty())
            .unwrap_or_default();
        let shown = files.partition_point(|f| f.scan <= now);
        let first = shown.saturating_sub(RING_SIZE as usize);
        let mut by_seq = HashMap::new();
        let newest_first = (first..shown)
            .rev()
            .map(|i| {
                let f = &files[i];
                let seq = (i % RING_SIZE as usize) as u16;
                by_seq.insert(seq, f.path.clone());
                RingEntry {
                    seq,
                    size: Some(f.size),
                    mtime: f.archived + chrono::Duration::seconds(PUBLISH_LAG_SECS),
                }
            })
            .collect();
        self.listed.insert(source.clone(), by_seq);
        Ok(RingListing { newest_first, last: None, malformed: 0 })
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let path = self
            .listed
            .get(source)
            .and_then(|slots| slots.get(&seq))
            .ok_or_else(|| FetchError::Missing { op: "READ", file: format!("{source} slot {seq}") })?;
        fs::read(path).map_err(|e| FetchError::io(path, e))
    }

    fn list_sites(&mut self, product: &ProductSpec, _now: DateTime<Utc>) -> Result<Vec<crate::listing::SiteDir>, FetchError> {
        Err(FetchError::Remote { op: "LIST", message: format!("{}: not in archive event {}", product.dir(), self.event.slug) })
    }

    fn release(&mut self) {}

    fn transport(&self, _source: &SourceId) -> Option<Via> {
        Some(Via { transport: Transport::Archive, fallback: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{archive::parse_time, cache::validate_frame_bytes, CacheConfig, RadarCache};

    const P94: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../darxen_core/tests/fixtures/p94r0-sample.sn");

    fn at(s: &str) -> DateTime<Utc> {
        parse_time(s).unwrap()
    }

    fn event(dir: &std::path::Path) -> ReplayEvent {
        ReplayEvent {
            dir: dir.to_owned(),
            slug: "test".into(),
            title: "Test".into(),
            sites: vec!["KTBW".into(), "KMLB".into()],
            start: at("2022-09-28T18:00Z"),
            end: at("2022-09-28T20:00Z"),
            focus: at("2022-09-28T19:00Z"),
        }
    }

    /// `n` N0B files 5 min apart from 18:00Z, with unreadable headers (their
    /// scan time is the archive time).
    fn write_files(dir: &std::path::Path, product: &str, n: usize) {
        let d = dir.join("KTBW").join(product);
        fs::create_dir_all(&d).unwrap();
        for i in 0..n {
            let t = at("2022-09-28T18:00Z") + chrono::Duration::minutes(5 * i as i64);
            fs::write(d.join(format!("KTBW_{product}_{}.l3", t.format("%Y%m%d_%H%M%S"))), vec![i as u8; 10]).unwrap();
        }
    }

    #[test]
    fn a_listing_is_the_files_at_or_before_now_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), "N0B", 25);
        let mut remote = ArchiveRemote::new(event(dir.path()));
        let source = SourceId::new("KTBW", "N0B").unwrap();
        let listing = remote.list(&source, at("2022-09-28T19:00Z")).unwrap();
        assert_eq!(listing.newest_first.len(), 13, "18:00 … 19:00");
        let newest = listing.newest().unwrap();
        assert_eq!((newest.seq, newest.mtime), (12, at("2022-09-28T19:01Z")), "a minute's lag");
        assert!(listing.newest_first.windows(2).all(|w| w[0].mtime > w[1].mtime));
        assert_eq!(remote.retrieve(&source, 12).unwrap(), vec![12u8; 10]);
        assert!(matches!(remote.retrieve(&source, 20), Err(FetchError::Missing { .. })), "not listed yet");
        assert!(remote.list(&source, at("2022-09-28T17:00Z")).unwrap().newest_first.is_empty());
    }

    #[test]
    fn a_ring_holds_at_most_251_slots() {
        let dir = tempfile::tempdir().unwrap();
        write_files(dir.path(), "N0B", 300);
        let mut remote = ArchiveRemote::new(event(dir.path()));
        let listing = remote.list(&SourceId::new("KTBW", "N0B").unwrap(), at("2022-09-30T00:00Z")).unwrap();
        assert_eq!(listing.newest_first.len(), RING_SIZE as usize);
        assert_eq!(listing.newest().unwrap().seq, (299 % 251) as u16);
        let seqs: std::collections::HashSet<u16> = listing.newest_first.iter().map(|e| e.seq).collect();
        assert_eq!(seqs.len(), RING_SIZE as usize, "every slot once");
    }

    #[test]
    fn n0q_is_served_from_n0b_and_validates() {
        let dir = tempfile::tempdir().unwrap();
        // A real product 94 file filed as N0B stands in for a 153 here: the
        // code check is the point.
        let d = dir.path().join("KTBW/N0B");
        fs::create_dir_all(&d).unwrap();
        let bytes = fs::read(P94).unwrap();
        fs::write(d.join("KTBW_N0B_20220918_184832.l3"), &bytes).unwrap();
        let mut remote = ArchiveRemote::new(event(dir.path()));
        let n0q = SourceId::new("KTBW", "N0Q").unwrap();
        assert_eq!(ArchiveRemote::archive_names(n0q.product()), ["N0Q", "N0B"]);
        let listing = remote.list(&n0q, at("2022-09-18T19:00Z")).unwrap();
        assert_eq!(listing.newest_first.len(), 1);
        let entry = listing.newest().unwrap();
        assert_eq!(entry.mtime, at("2022-09-18T18:49:32Z"), "the header's scan time decides, the name's gives the mtime");
        assert!(validate_frame_bytes(&n0q, &bytes).is_ok());
        // Product 94 where N0B (153) is expected passes as its equivalent;
        // where N0C (161) is, it does not.
        assert!(validate_frame_bytes(&SourceId::new("KTBW", "N0B").unwrap(), &bytes).is_ok());
        assert!(validate_frame_bytes(&SourceId::new("KTBW", "N0C").unwrap(), &bytes).is_err());
        // And through a cache, as the app reads it.
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = RadarCache::new(CacheConfig::new(cache_dir.path()), ArchiveRemote::new(event(dir.path())))
            .with_clock(Arc::new(|| at("2022-09-18T19:00Z")));
        let report = cache.sync(&n0q, 4).unwrap();
        assert_eq!((report.frames.len(), report.downloaded), (1, 1));
        assert_eq!(report.via.map(|v| v.transport), Some(Transport::Archive));
    }

    /// The P94 sample with its volume scan time set to `scan`.
    fn sweep_at(scan: DateTime<Utc>) -> Vec<u8> {
        let mut bytes = fs::read(P94).unwrap();
        let message = bytes.len() - darxen_core::radar::wmo::frame(&bytes).unwrap().message.len();
        // PDB HW21 (days since 1969-12-31) and HW22–23 (seconds after midnight).
        let days = scan.timestamp().div_euclid(86_400) + 1;
        let seconds = scan.timestamp().rem_euclid(86_400);
        bytes[message + 40..message + 42].copy_from_slice(&(days as u16).to_be_bytes());
        bytes[message + 42..message + 46].copy_from_slice(&(seconds as u32).to_be_bytes());
        bytes
    }

    #[test]
    fn a_replay_gone_back_in_time_forgets_its_future() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("KTBW/N0Q");
        fs::create_dir_all(&d).unwrap();
        for i in 0..12 {
            let t = at("2022-09-28T18:00Z") + chrono::Duration::minutes(5 * i);
            fs::write(d.join(format!("KTBW_N0Q_{}.l3", t.format("%Y%m%d_%H%M%S"))), sweep_at(t)).unwrap();
        }
        let source = SourceId::new("KTBW", "N0Q").unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        let cache_at = |now: &'static str| {
            let config = CacheConfig { max_frames_per_product: 6, ..CacheConfig::new(cache_dir.path()) };
            RadarCache::new(config, ArchiveRemote::new(event(dir.path())))
                .with_clock(Arc::new(move || at(now)))
                .forgetting_future()
        };
        // A run that stopped at 18:55 keeps 18:30 … 18:55.
        let late = cache_at("2022-09-28T18:56Z").sync(&source, 6).unwrap();
        assert_eq!(late.frames.last().unwrap().scan_time, at("2022-09-28T18:55Z"));
        // Before any sync (a monitor's first window), the cache alone
        // already leaves out that future.
        let cached = cache_at("2022-09-28T18:41Z").cached_frames(&source).unwrap();
        assert_eq!(cached.last().unwrap().scan_time, at("2022-09-28T18:40Z"));
        let latest = cache_at("2022-09-28T18:41Z").latest_cached(&source).unwrap().unwrap();
        assert_eq!(latest.scan_time, at("2022-09-28T18:40Z"));
        // Stopped at 18:21 now, a minute later by the wall clock: 18:20 is
        // the newest, not 18:55 (the recheck delay would have kept the cache),
        // and pruning to six doesn't drop the scans just fetched.
        let early = cache_at("2022-09-28T18:21Z").sync(&source, 4).unwrap();
        let scans: Vec<_> = early.frames.iter().map(|f| f.scan_time.format("%H:%M").to_string()).collect();
        assert_eq!(scans, ["18:05", "18:10", "18:15", "18:20"]);
        assert!(early.frames.iter().all(|f| f.path.exists()));
        // Without forgetting, a second run at 18:21 takes the cache's
        // newest (checked under a minute ago): the later run's 18:55.
        let plain_dir = tempfile::tempdir().unwrap();
        let plain = |now: &'static str| {
            RadarCache::new(CacheConfig::new(plain_dir.path()), ArchiveRemote::new(event(dir.path())))
                .with_clock(Arc::new(move || at(now)))
        };
        plain("2022-09-28T18:56Z").sync(&source, 6).unwrap();
        plain("2022-09-28T18:21Z").sync(&source, 4).unwrap();
        assert_eq!(plain("2022-09-28T18:21Z").fetch_latest(&source).unwrap().scan_time, at("2022-09-28T18:55Z"));
        assert_eq!(cache_at("2022-09-28T18:21Z").fetch_latest(&source).unwrap().scan_time, at("2022-09-28T18:20Z"));
    }

    #[test]
    fn another_site_is_not_in_the_event() {
        let dir = tempfile::tempdir().unwrap();
        let mut remote = ArchiveRemote::new(event(dir.path()));
        let err = remote.list(&SourceId::new("KTLX", "N0Q").unwrap(), at("2022-09-28T19:00Z")).unwrap_err();
        assert!(err.to_string().contains("KTLX: not in archive event test"), "{err}");
        // A product the event lacks at one of its sites: an empty ring.
        let empty = remote.list(&SourceId::new("KMLB", "N0Q").unwrap(), at("2022-09-28T19:00Z")).unwrap();
        assert!(empty.newest_first.is_empty());
    }

    #[test]
    fn equivalent_aliases() {
        assert_eq!(equivalent_alias("N0Q").as_deref(), Some("N0B"));
        assert_eq!(equivalent_alias("N1G").as_deref(), Some("N1U"));
        assert_eq!(equivalent_alias("NAB").as_deref(), Some("NAQ"));
        assert_eq!(equivalent_alias("N0S"), None);
        assert_eq!(equivalent_alias("NCR"), None);
    }
}
