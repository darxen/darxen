//! [`AwsLevel3Remote`]: the super-resolution products, live from the public
//! AWS bucket `unidata-nexrad-level3`, served as tgftp-style rings.
//!
//! tgftp stopped carrying super resolution (its `00n0b`/`00n0g` folders
//! hold a handful of sites, nothing newer than 2024–25); the bucket gets
//! every product NOAAPort carries within a minute, one N0B per 0.5° scan.
//!
//! * A source's keys (`TBW_N0B_2026_12_18_21_23_19`) sort by time, and are
//!   remembered ([`AwsRing`]): the first listing reads the last twelve
//!   hours, each poll after it only the keys after the newest seen.
//! * Each key becomes ring slot [`ring_seq`] of its time, so a cached frame
//!   keeps its slot across polls and restarts; `sn.last` is the newest.
//! * A slot is retrieved by the key it had in the last listing; the objects
//!   are the same WMO-framed products tgftp serves.
//! * Clones share the keys and the connections, so several can fetch at
//!   once.
//! * Errors: an HTTP failure is [`FetchError::Remote`] (unreachable); a
//!   missing object is [`FetchError::Missing`]; nothing in twelve hours is
//!   an empty listing (no frames).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

use chrono::{DateTime, Utc};
use ureq::{config::Config, Agent};

use super::{RadarRemote, Transport, Via};
use crate::{
    listing::RingListing,
    s3::{AwsRing, NotAListing, AWS_BASE},
    FetchError, SourceId,
};

/// Largest response accepted (an N0B in a hurricane is about 400 KB).
const MAX_BODY_BYTES: u64 = 16 << 20;

/// Listing pages followed per prefix (twelve hours have about 250 keys).
const MAX_PAGES: usize = 4;

/// What a GET came back with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Got {
    Body(Vec<u8>),
    /// A status other than 200.
    Status(u16),
}

/// Requests, and so connections, at once ([`RadarRemote::max_requests`]).
pub(crate) const MAX_REQUESTS: usize = 6;

/// Gives up after this long without a byte.
const STALL_TIMEOUT: Duration = Duration::from_secs(20);

/// Fetches a URL: [`ureq`] in the app, a fake in tests.
pub type Getter = Box<dyn Fn(&str) -> Result<Got, String> + Send + Sync>;

/// A client for the AWS buckets: it waits for a download as long as bytes
/// keep coming ([`STALL_TIMEOUT`]), up to `total`.
pub(crate) fn ureq_agent(total: Duration) -> Agent {
    Config::builder()
        .http_status_as_error(false)
        .timeout_resolve(Some(STALL_TIMEOUT))
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_per_read(Some(STALL_TIMEOUT))
        .timeout_per_write(Some(STALL_TIMEOUT))
        .timeout_global(Some(total))
        .user_agent(concat!("darxen/", env!("CARGO_PKG_VERSION")))
        .max_idle_connections(MAX_REQUESTS)
        .max_idle_connections_per_host(MAX_REQUESTS)
        .build()
        .into()
}

fn level3_agent() -> Agent {
    ureq_agent(Duration::from_secs(10 * 60))
}

/// GETs `url`, of at most `max_bytes`. Only a base that is itself plain
/// HTTP (a local test server) is fetched that way.
pub(crate) fn fetch(agent: &Agent, url: &str, max_bytes: u64) -> Result<Got, String> {
    let mut span = darxen_perf::span("net", "GET").with("via", "aws").with("url", url);
    let got = (|| {
        let request = agent.get(url).config().https_only(!url.starts_with("http://")).build();
        let mut response = request.call().map_err(|e| e.to_string())?;
        match response.status().as_u16() {
            200 => response.body_mut().with_config().limit(max_bytes).read_to_vec().map(Got::Body).map_err(|e| e.to_string()),
            status => Ok(Got::Status(status)),
        }
    })();
    if span.recording() {
        match &got {
            Ok(Got::Body(body)) => span.arg("bytes", body.len()),
            Ok(Got::Status(status)) => span.arg("status", status),
            Err(e) => span.arg("error", e),
        }
    }
    got
}

/// [`Getter`] over a kept-alive [`ureq`] agent, dropped by
/// [`AwsLevel3Remote::release`].
fn ureq_getter(agent: Arc<Mutex<Agent>>) -> Getter {
    Box::new(move |url| {
        let agent = agent.lock().unwrap_or_else(PoisonError::into_inner).clone();
        fetch(&agent, url, MAX_BODY_BYTES)
    })
}

/// The super-resolution products from the AWS bucket (see the module note).
/// Clones share everything.
#[derive(Clone)]
pub struct AwsLevel3Remote {
    inner: Arc<Inner>,
}

struct Inner {
    base: String,
    get: Getter,
    /// The agent behind `get`, when it is [`ureq`]'s.
    agent: Option<Arc<Mutex<Agent>>>,
    /// Never locked during a request.
    rings: Mutex<HashMap<SourceId, AwsRing>>,
}

impl AwsLevel3Remote {
    /// The bucket at `base` ([`AWS_BASE`]) over HTTPS.
    pub fn new(base: &str) -> Self {
        let agent = Arc::new(Mutex::new(level3_agent()));
        Self::over(base, ureq_getter(Arc::clone(&agent)), Some(agent))
    }

    /// The bucket, or `DARXEN_AWS_L3_BASE` when set (a local test server).
    pub fn from_env() -> Self {
        static BASE: OnceLock<String> = OnceLock::new();
        let base = BASE.get_or_init(|| match std::env::var("DARXEN_AWS_L3_BASE") {
            Ok(base) if !base.trim().is_empty() => base.trim().to_owned(),
            _ => AWS_BASE.to_owned(),
        });
        Self::new(base)
    }

    /// The bucket at `base`, fetched through `get`.
    pub fn with_getter(base: &str, get: Getter) -> Self {
        Self::over(base, get, None)
    }

    fn over(base: &str, get: Getter, agent: Option<Arc<Mutex<Agent>>>) -> Self {
        let base = base.trim_end_matches('/').to_owned();
        AwsLevel3Remote { inner: Arc::new(Inner { base, get, agent, rings: Mutex::default() }) }
    }

    fn rings(&self) -> MutexGuard<'_, HashMap<SourceId, AwsRing>> {
        self.inner.rings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The bucket's product name for `source`: its alias (`N0B` for `00n0b`).
    fn product(source: &SourceId) -> Result<&'static str, FetchError> {
        source.product().alias().ok_or_else(|| FetchError::InvalidProduct(source.product().name().to_owned()))
    }

    fn get_text(&self, url: &str) -> Result<String, FetchError> {
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{url}: {message}") };
        match (self.inner.get)(url).map_err(failed)? {
            Got::Body(body) => String::from_utf8(body).map_err(|_| failed("not text".into())),
            Got::Status(status) => Err(failed(format!("HTTP {status}"))),
        }
    }
}

impl From<NotAListing> for FetchError {
    fn from(e: NotAListing) -> Self {
        FetchError::Remote { op: "LIST", message: e.to_string() }
    }
}

impl RadarRemote for AwsLevel3Remote {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        let product = Self::product(source)?;
        let site = source.site().to_owned();
        let query = self.rings().entry(source.clone()).or_default().query(&site, product, now);
        let objects = query.query().list_all(&self.inner.base, MAX_PAGES, |url| self.get_text(url))?.keys;
        let mut rings = self.rings();
        let ring = rings.entry(source.clone()).or_default();
        ring.merge(&site, product, objects, now);
        Ok(ring.listing())
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let key = self
            .rings()
            .get(source)
            .and_then(|ring| ring.key_at(seq))
            .map(|o| o.key.clone())
            .ok_or_else(|| FetchError::Missing { op: "GET", file: format!("{source} slot {seq}") })?;
        let url = format!("{}/{key}", self.inner.base);
        let failed = |message: String| FetchError::Remote { op: "GET", message: format!("{url}: {message}") };
        match (self.inner.get)(&url).map_err(failed)? {
            Got::Body(bytes) => Ok(bytes),
            Got::Status(403 | 404) => Err(FetchError::Missing { op: "GET", file: key }),
            Got::Status(status) => Err(failed(format!("HTTP {status}"))),
        }
    }

    fn max_requests(&self) -> usize {
        MAX_REQUESTS
    }

    /// Drops the kept-alive connections (the next request reconnects).
    /// Requests under way finish on theirs.
    fn release(&mut self) {
        if let Some(agent) = &self.inner.agent {
            *agent.lock().unwrap_or_else(PoisonError::into_inner) = level3_agent();
        }
    }

    fn transport(&self, _source: &SourceId) -> Option<Via> {
        Some(Via { transport: Transport::Aws, fallback: false })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::TimeZone;

    use super::*;
    use crate::{
        cache::validate_frame_bytes,
        remote::FakeRemote,
        s3::ring_seq,
        CacheConfig, RadarCache,
    };

    const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/aws");
    const HOUR: &str = include_str!("../../tests/data/aws/tbw_n0b_hour.xml");

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    /// A bucket holding the live hour fixture and its newest object.
    fn bucket(requests: Arc<Mutex<Vec<String>>>) -> Getter {
        let n0b = std::fs::read(format!("{DATA}/TBW_N0B_2026_12_19_02_58_56")).unwrap();
        Box::new(move |url| {
            requests.lock().unwrap().push(url.to_owned());
            if url.contains("prefix=TBW_N0B_&start-after=TBW_N0B_2026_12_18_15") {
                Ok(Got::Body(HOUR.as_bytes().to_vec()))
            } else if url.contains("list-type=2") {
                let empty = r#"<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><IsTruncated>false</IsTruncated></ListBucketResult>"#;
                Ok(Got::Body(empty.as_bytes().to_vec()))
            } else if url.ends_with("/TBW_N0B_2026_12_19_02_58_56") {
                Ok(Got::Body(n0b.clone()))
            } else {
                Ok(Got::Status(404))
            }
        })
    }

    #[test]
    fn retrieve_fetches_the_key_the_slot_had() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut remote = AwsLevel3Remote::with_getter("http://bucket", bucket(Arc::clone(&requests)));
        let source = SourceId::new("KTBW", "N0B").unwrap();
        let now = at("2026-12-19T03:01:00Z");
        let listing = remote.list(&source, now).unwrap();
        assert_eq!(listing.newest_first.len(), 21);
        let newest = listing.newest_first[0];
        assert_eq!(newest.seq, ring_seq(at("2026-12-19T02:58:56Z")));
        assert_eq!(requests.lock().unwrap().len(), 1, "a cold listing is one request: {requests:?}");

        // By a clone, which has the keys too.
        let bytes = remote.clone().retrieve(&source, newest.seq).unwrap();
        assert_eq!(requests.lock().unwrap().last().unwrap(), "http://bucket/TBW_N0B_2026_12_19_02_58_56");
        // The bucket's objects are the products tgftp serves, WMO header and all.
        let scan = validate_frame_bytes(&source, &bytes).unwrap();
        assert!(scan <= at("2026-12-19T02:58:56Z") && scan > at("2026-12-19T02:50:00Z"), "{scan}");
        // A slot the listing didn't have, and an object gone since.
        assert!(matches!(remote.retrieve(&source, (newest.seq + 1) % 1506), Err(FetchError::Missing { .. })));
        assert!(matches!(remote.retrieve(&source, listing.newest_first[1].seq), Err(FetchError::Missing { .. })));

        // The next poll asks only for what came after the newest key.
        requests.lock().unwrap().clear();
        remote.list(&source, now + chrono::Duration::minutes(1)).unwrap();
        let polled = requests.lock().unwrap().clone();
        assert_eq!(polled.len(), 1, "{polled:?}");
        assert!(polled.iter().all(|u| u.contains("&start-after=TBW_N0B_2026_12_19_02_58_56")), "{polled:?}");
        assert_eq!(remote.transport(&source).unwrap().transport.to_string(), "AWS");
    }

    #[test]
    fn failures_map_to_fetch_errors() {
        let source = SourceId::new("KTBW", "N0B").unwrap();
        let now = at("2026-12-19T03:01:00Z");
        let mut down = AwsLevel3Remote::with_getter("http://bucket", Box::new(|_| Err("connection refused".into())));
        let e = down.list(&source, now).unwrap_err();
        assert!(matches!(e, FetchError::Remote { .. }) && e.to_string().contains("connection refused"), "{e}");
        let mut unavailable = AwsLevel3Remote::with_getter("http://bucket", Box::new(|_| Ok(Got::Status(503))));
        assert!(unavailable.list(&source, now).unwrap_err().to_string().contains("HTTP 503"));
        let mut portal = AwsLevel3Remote::with_getter("http://bucket", Box::new(|_| Ok(Got::Body(b"<html/>".to_vec()))));
        assert!(matches!(portal.list(&source, now), Err(FetchError::Remote { .. })));

        // Nothing for twelve hours: an empty ring, which the cache reports as
        // no frames.
        let empty = Arc::new(Mutex::new(Vec::new()));
        let remote = AwsLevel3Remote::with_getter("http://bucket", bucket(empty));
        let dir = tempfile::tempdir().unwrap();
        let cache = RadarCache::new(CacheConfig::new(dir.path()), remote)
            .with_clock(Arc::new(|| Utc.with_ymd_and_hms(2026, 12, 25, 12, 0, 0).unwrap()));
        assert!(matches!(cache.sync(&source, 6), Err(FetchError::NoFrames(_))));
    }

    #[test]
    fn the_cache_syncs_hd_frames_from_the_bucket() {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let remote = AwsLevel3Remote::with_getter("http://bucket", bucket(Arc::clone(&requests)));
        let dir = tempfile::tempdir().unwrap();
        let cache = RadarCache::new(CacheConfig::new(dir.path()), remote)
            .with_clock(Arc::new(|| Utc.with_ymd_and_hms(2026, 12, 19, 3, 1, 0).unwrap()));
        let source = SourceId::new("KTBW", "N0B").unwrap();
        let report = cache.sync(&source, 1).unwrap();
        assert_eq!((report.downloaded, report.frames.len()), (1, 1));
        assert_eq!(report.via.unwrap().transport, Transport::Aws);
        assert!(report.frames[0].path.starts_with(dir.path().join("level3").join("ktbw").join("DS.00n0b")));
    }

    #[test]
    fn a_long_loop_fills_in_clear_air() {
        // 100 scans seven minutes apart: 60 of them reach back seven hours.
        let n0b = std::fs::read(format!("{DATA}/TBW_N0B_2026_12_19_02_58_56")).unwrap();
        let now = at("2026-12-19T03:01:00Z");
        let sent = |i: i64| at("2026-12-19T02:58:56Z") - chrono::Duration::minutes(7 * i);
        let contents: String = (0..100)
            .rev()
            .map(|i| {
                let key = sent(i).format("TBW_N0B_%Y_%m_%d_%H_%M_%S");
                let modified = sent(i).format("%Y-%m-%dT%H:%M:%S.000Z");
                format!("<Contents><Key>{key}</Key><LastModified>{modified}</LastModified><Size>{}</Size></Contents>", n0b.len())
            })
            .collect();
        let xml = format!("<ListBucketResult><IsTruncated>false</IsTruncated>{contents}</ListBucketResult>");
        let body = n0b.clone();
        let remote = AwsLevel3Remote::with_getter(
            "http://bucket",
            Box::new(move |url| Ok(Got::Body(if url.contains("list-type=2") { xml.clone().into_bytes() } else { body.clone() }))),
        );
        let dir = tempfile::tempdir().unwrap();
        let config = CacheConfig { max_files_per_sync: 60, ..CacheConfig::new(dir.path()) };
        let cache = RadarCache::new(config, remote).with_clock(Arc::new(move || now));
        let source = SourceId::new("KTBW", "N0B").unwrap();

        // One frame is cached under the slot it had when these rings had 251.
        let old = crate::listing::RingEntry {
            seq: ring_seq(sent(30)) % crate::listing::RING_SIZE,
            size: Some(n0b.len() as u64),
            mtime: sent(30),
        };
        assert_ne!(old.seq, ring_seq(sent(30)));
        crate::DiskCache::new(dir.path()).store(&source, &old, &n0b).unwrap();

        let report = cache.sync(&source, 60).unwrap();
        assert_eq!((report.frames.len(), report.downloaded), (60, 59), "{:?}", report.errors);
    }

    #[test]
    fn routing_sends_super_resolution_to_aws() {
        let nws = FakeRemote::new();
        let aws = FakeRemote::new();
        let dir = tempfile::tempdir().unwrap();
        let cache = RadarCache::routed(CacheConfig::new(dir.path()), nws.clone(), aws.clone());
        for product in ["N0B", "00n0b", "N1G", "NAB"] {
            assert!(matches!(cache.sync(&SourceId::new("KTBW", product).unwrap(), 1), Err(FetchError::NoFrames(_))));
        }
        for product in ["p94r0", "N0Q", "N0U", "TZL", "NCR"] {
            assert!(matches!(cache.sync(&SourceId::new("KTBW", product).unwrap(), 1), Err(FetchError::NoFrames(_))));
        }
        assert_eq!((aws.list_count(), nws.list_count()), (4, 5));
        cache.release_remote();
        assert_eq!((aws.release_count(), nws.release_count()), (1, 1));
    }
}
