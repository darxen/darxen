//! Where frames come from: the [`RadarRemote`] transport trait, the
//! [`HttpsRemote`] and [`FtpRemote`] for the NWS server, [`NwsRemote`] (HTTPS
//! falling back to FTP), [`AwsLevel3Remote`] for super resolution from the
//! AWS bucket, and an in-memory [`FakeRemote`] for tests.

#[cfg(not(target_arch = "wasm32"))]
mod archive;
#[cfg(not(target_arch = "wasm32"))]
mod aws;
#[cfg(not(target_arch = "wasm32"))]
mod fallback;
#[cfg(not(target_arch = "wasm32"))]
mod ftp;
#[cfg(not(target_arch = "wasm32"))]
mod https;

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, PoisonError},
};

use chrono::{DateTime, Utc};

#[cfg(not(target_arch = "wasm32"))]
pub use archive::{equivalent_alias, ArchiveRemote};
#[cfg(not(target_arch = "wasm32"))]
pub use aws::{AwsLevel3Remote, Got, Getter};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use aws::{fetch as aws_fetch, ureq_agent as aws_agent, MAX_REQUESTS as AWS_REQUESTS};
#[cfg(not(target_arch = "wasm32"))]
pub use fallback::{Backend, FallbackConfig, FallbackRemote, NwsRemote, TransportMode};
#[cfg(not(target_arch = "wasm32"))]
pub use ftp::{FtpConfig, FtpRemote};
#[cfg(not(target_arch = "wasm32"))]
pub use https::{HttpsConfig, HttpsRemote};

/// A wire protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    Https,
    Ftp,
    /// [`FakeRemote`].
    Fake,
    /// [`ArchiveRemote`]: an archived event on disk.
    Archive,
    /// [`AwsLevel3Remote`]: the super-resolution products, from the AWS
    /// bucket.
    Aws,
}

impl std::fmt::Display for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Transport::Https => "HTTPS",
            Transport::Ftp => "FTP",
            Transport::Fake => "fake",
            Transport::Archive => "archive",
            Transport::Aws => "AWS",
        })
    }
}

/// How a source's latest listing was fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Via {
    pub transport: Transport,
    /// By the backup, because the preferred transport is unavailable.
    pub fallback: bool,
}

use crate::{
    listing::{seq_file_name, RingListing, SiteDir, RING_SIZE},
    FetchError, ProductSpec, SourceId,
};

/// A server holding NWS-style `sn.NNNN` product rings.
///
/// Implementations do their own wire format (FTP `LIST` today; an HTTPS
/// index later) and hand back a parsed, ordered [`RingListing`], so the
/// cache never sees transport details.
pub trait RadarRemote: Send {
    /// Lists `source`'s ring. `now` is the time of the request, for listings
    /// whose dates leave the year out.
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError>;

    /// Downloads ring slot `seq` of `source`.
    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError>;

    /// The site directories of `product` and when each was last written: one
    /// request for the whole network (the outage index, `DS.75ftm/`).
    fn list_sites(&mut self, product: &ProductSpec, _now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        Err(FetchError::Remote { op: "LIST", message: format!("{}: listing sites is not supported", product.dir()) })
    }

    /// How many requests its clones can usefully make at once, now: one,
    /// unless the transport has several connections.
    fn max_requests(&self) -> usize {
        1
    }

    /// Gives up any open connection before a long idle period (the NWS
    /// server drops sessions idle for 5 minutes). The next request reconnects.
    fn release(&mut self);

    /// How `source`'s latest listing was fetched, if known.
    fn transport(&self, _source: &SourceId) -> Option<Via> {
        None
    }
}

impl<R: RadarRemote + ?Sized> RadarRemote for Box<R> {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        (**self).list(source, now)
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        (**self).retrieve(source, seq)
    }

    fn list_sites(&mut self, product: &ProductSpec, now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        (**self).list_sites(product, now)
    }

    fn max_requests(&self) -> usize {
        (**self).max_requests()
    }

    fn release(&mut self) {
        (**self).release();
    }

    fn transport(&self, source: &SourceId) -> Option<Via> {
        (**self).transport(source)
    }
}

/// An in-memory server for tests: one ring per source, written the way the
/// NWS writes them, and listed as FTP `LIST` lines so the real parser runs.
///
/// Clones share state: keep one to add products and read the request
/// counters after handing another to a [`crate::RadarCache`].
#[derive(Debug, Clone, Default)]
pub struct FakeRemote {
    state: Arc<Mutex<FakeState>>,
}

#[derive(Debug, Default)]
struct FakeState {
    rings: HashMap<SourceId, FakeRing>,
    sites: HashMap<ProductSpec, Vec<SiteDir>>,
    list_count: usize,
    retr_count: usize,
    release_count: usize,
    offline: bool,
    /// 0 for the default, 1.
    max_requests: usize,
}

#[derive(Debug, Default)]
struct FakeRing {
    files: BTreeMap<u16, FakeFile>,
    next_seq: u16,
    last: Option<u16>,
}

#[derive(Debug, Clone)]
struct FakeFile {
    bytes: Vec<u8>,
    mtime: DateTime<Utc>,
}

impl FakeRemote {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes the next product for `source` land in slot `seq`.
    pub fn set_next_seq(&self, source: &SourceId, seq: u16) {
        self.state().rings.entry(source.clone()).or_default().next_seq = seq % RING_SIZE;
    }

    /// Writes a product into the next ring slot and points `sn.last` at it.
    /// Returns the slot.
    pub fn push(&self, source: &SourceId, bytes: Vec<u8>, mtime: DateTime<Utc>) -> u16 {
        let mut state = self.state();
        let ring = state.rings.entry(source.clone()).or_default();
        let seq = ring.next_seq;
        ring.files.insert(seq, FakeFile { bytes, mtime });
        ring.last = Some(seq);
        ring.next_seq = (seq + 1) % RING_SIZE;
        seq
    }

    /// Forgets `source`'s `sn.last`, as in rings the server writes without
    /// one.
    pub fn clear_last(&self, source: &SourceId) {
        if let Some(ring) = self.state().rings.get_mut(source) {
            ring.last = None;
        }
    }

    /// What [`RadarRemote::list_sites`] answers for `product`.
    pub fn set_sites(&self, product: &ProductSpec, sites: Vec<SiteDir>) {
        self.state().sites.insert(product.clone(), sites);
    }

    /// The `LIST` lines the server would send for `source`.
    pub fn listing_lines(&self, source: &SourceId) -> Vec<String> {
        let state = self.state();
        let Some(ring) = state.rings.get(source) else { return Vec::new() };
        let line = |name: String, file: &FakeFile, links: u8| {
            format!(
                "-rw-r--r--   {links} 205      10001  {:>10} {} {name}",
                file.bytes.len(),
                file.mtime.format("%b %e %H:%M")
            )
        };
        let mut lines = vec![format!("total {}", ring.files.len())];
        for (&seq, file) in &ring.files {
            let links = if ring.last == Some(seq) { 2 } else { 1 };
            lines.push(line(seq_file_name(seq), file, links));
        }
        if let Some(file) = ring.last.and_then(|seq| ring.files.get(&seq)) {
            lines.push(line("sn.last".to_owned(), file, 2));
        }
        lines
    }

    /// `LIST` requests served so far.
    pub fn list_count(&self) -> usize {
        self.state().list_count
    }

    /// `RETR` requests served so far.
    pub fn retr_count(&self) -> usize {
        self.state().retr_count
    }

    /// [`RadarRemote::release`] calls so far.
    pub fn release_count(&self) -> usize {
        self.state().release_count
    }

    pub fn reset_counts(&self) {
        let mut state = self.state();
        state.list_count = 0;
        state.retr_count = 0;
        state.release_count = 0;
    }

    /// While offline every request fails, as if the network were down.
    pub fn set_offline(&self, offline: bool) {
        self.state().offline = offline;
    }

    /// What [`RadarRemote::max_requests`] answers (1 by default).
    pub fn set_max_requests(&self, n: usize) {
        self.state().max_requests = n;
    }
}

impl RadarRemote for FakeRemote {
    fn list(&mut self, source: &SourceId, now: DateTime<Utc>) -> Result<RingListing, FetchError> {
        if self.state().offline {
            return Err(FetchError::Remote { op: "LIST", message: "fake remote is offline".into() });
        }
        let lines = self.listing_lines(source);
        self.state().list_count += 1;
        Ok(RingListing::from_ftp_lines(&lines, now))
    }

    fn retrieve(&mut self, source: &SourceId, seq: u16) -> Result<Vec<u8>, FetchError> {
        let mut state = self.state();
        if state.offline {
            return Err(FetchError::Remote { op: "RETR", message: "fake remote is offline".into() });
        }
        state.retr_count += 1;
        state
            .rings
            .get(source)
            .and_then(|ring| ring.files.get(&seq))
            .map(|file| file.bytes.clone())
            .ok_or_else(|| FetchError::Missing { op: "RETR", file: seq_file_name(seq) })
    }

    fn list_sites(&mut self, product: &ProductSpec, _now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        let mut state = self.state();
        if state.offline {
            return Err(FetchError::Remote { op: "LIST", message: "fake remote is offline".into() });
        }
        state.list_count += 1;
        Ok(state.sites.get(product).cloned().unwrap_or_default())
    }

    fn max_requests(&self) -> usize {
        self.state().max_requests.max(1)
    }

    fn release(&mut self) {
        self.state().release_count += 1;
    }

    fn transport(&self, _source: &SourceId) -> Option<Via> {
        Some(Via { transport: Transport::Fake, fallback: false })
    }
}
