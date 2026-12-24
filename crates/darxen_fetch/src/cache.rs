//! The on-disk frame store.
//!
//! Layout: `<root>/level3/<site>/<product dir>/<scan>_<mtime>_<seq>.sn`, e.g.
//! `level3/ktbw/DS.p94r0/1794281220_1794281220_0087.sn`, where `scan` is the
//! volume scan time from the file's Product Description Block and `mtime` the
//! server's modification time, both Unix seconds, and `seq` the ring slot.
//! Listing a directory therefore yields every [`CachedFrame`] without
//! opening a file, and a ring slot is recognised as already cached by its
//! `(seq, mtime)`, and its size when the listing gives an exact one. FTP and
//! HTTPS list the same minute for a file, so a frame downloaded over one is
//! reused by the other; a slot is rewritten every few minutes at most, and
//! the 251-slot ring never wraps within a minute.
//!
//! Files are validated before they are stored and written atomically
//! (temporary file + rename), so the cache never holds a partial download.

use std::{fmt, path::PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

use chrono::{DateTime, Utc};
use darxen_core::radar::{parse_headers, wmo};

use crate::{
    listing::{RingEntry, RING_SIZE},
    SourceId,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::FetchError;

/// Name of the file recording when a directory was last checked remotely.
#[cfg(not(target_arch = "wasm32"))]
const CHECKED_FILE: &str = ".last_check";
/// Temporary files older than this are leftovers of an interrupted write.
#[cfg(not(target_arch = "wasm32"))]
const STALE_TMP_AGE: Duration = Duration::from_secs(10 * 60);

/// A frame on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedFrame {
    pub path: PathBuf,
    /// Volume scan start (Product Description Block), UTC.
    pub scan_time: DateTime<Utc>,
    /// The server mtime (either transport; the name predates HTTPS) when
    /// it was downloaded, to the minute.
    pub ftp_mtime: DateTime<Utc>,
    /// Ring slot it was downloaded from.
    pub seq: u16,
    pub size_bytes: u64,
}

impl CachedFrame {
    /// Whether this is the download of `entry`, as currently listed. Frames
    /// from the AWS bucket cached while its rings had [`RING_SIZE`] slots
    /// ([`crate::s3::RING_SLOTS`] now) carry the slot within that.
    pub fn is_download_of(&self, entry: &RingEntry) -> bool {
        (self.seq == entry.seq || self.seq == entry.seq % RING_SIZE) && self.ftp_mtime == entry.mtime && entry.size.is_none_or(|s| s == self.size_bytes)
    }

    /// Reads the file.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read(&self) -> Result<Vec<u8>, FetchError> {
        fs::read(&self.path).map_err(|e| FetchError::io(&self.path, e))
    }
}

/// What a cached frame's file name (`<scan>_<mtime>_<seq>.sn`) records: its
/// [`Display`](fmt::Display) is the name, and [`parse`](Self::parse)
/// recovers all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheFileName {
    /// Volume scan start.
    pub scan_time: DateTime<Utc>,
    /// The server mtime.
    pub mtime: DateTime<Utc>,
    /// Ring slot.
    pub seq: u16,
}

impl CacheFileName {
    /// The name's parts; `None` for anything else.
    pub fn parse(name: &str) -> Option<CacheFileName> {
        let mut parts = name.strip_suffix(".sn")?.split('_');
        let scan_time = DateTime::from_timestamp(parts.next()?.parse().ok()?, 0)?;
        let mtime = DateTime::from_timestamp(parts.next()?.parse().ok()?, 0)?;
        let seq = parts.next()?.parse().ok()?;
        parts.next().is_none().then_some(CacheFileName { scan_time, mtime, seq })
    }
}

impl fmt::Display for CacheFileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{}_{:04}.sn", self.scan_time.timestamp(), self.mtime.timestamp(), self.seq)
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// The default cache root: `$XDG_CACHE_HOME/darxen`, else
/// `$HOME/.cache/darxen` (`%LOCALAPPDATA%\darxen` on Windows), else
/// `<temp dir>/darxen`.
pub fn default_cache_dir() -> PathBuf {
    let from_env = |var: &str| std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(xdg) = from_env("XDG_CACHE_HOME") {
        return xdg.join("darxen");
    }
    if cfg!(windows)
        && let Some(local) = from_env("LOCALAPPDATA")
    {
        return local.join("darxen");
    }
    if let Some(home) = from_env("HOME") {
        return home.join(".cache").join("darxen");
    }
    std::env::temp_dir().join("darxen")
}

/// Level III frames under one cache root.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone)]
pub struct DiskCache {
    root: PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl DiskCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        DiskCache { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/level3/<site>/<product dir>`.
    pub fn dir(&self, source: &SourceId) -> PathBuf {
        self.root.join("level3").join(source.site()).join(source.product().dir())
    }

    /// Every cached frame, oldest scan first. Files that are not frames
    /// (temporaries, the check marker, anything else) are ignored.
    pub fn frames(&self, source: &SourceId) -> Result<Vec<CachedFrame>, FetchError> {
        let dir = self.dir(source);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(FetchError::io(&dir, e)),
        };
        let mut frames = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| FetchError::io(&dir, e))?;
            let Some(CacheFileName { scan_time, mtime: ftp_mtime, seq }) =
                entry.file_name().to_str().and_then(CacheFileName::parse)
            else {
                continue;
            };
            let Ok(meta) = entry.metadata() else { continue }; // removed meanwhile
            if !meta.is_file() {
                continue;
            }
            frames.push(CachedFrame { path: entry.path(), scan_time, ftp_mtime, seq, size_bytes: meta.len() });
        }
        frames.sort_by_key(|f| (f.scan_time, f.ftp_mtime, f.seq));
        Ok(frames)
    }

    /// The newest cached scan.
    pub fn latest(&self, source: &SourceId) -> Result<Option<CachedFrame>, FetchError> {
        Ok(self.frames(source)?.pop())
    }

    /// Checks `bytes` is a Level III product of `source`'s kind and stores it
    /// as the download of ring slot `entry`.
    pub fn store(&self, source: &SourceId, entry: &RingEntry, bytes: &[u8]) -> Result<CachedFrame, FetchError> {
        let scan_time = validate_frame_bytes(source, bytes).map_err(|reason| FetchError::InvalidFrame {
            source_id: source.to_string(),
            file: entry.file_name(),
            reason,
        })?;
        let dir = self.dir(source);
        fs::create_dir_all(&dir).map_err(|e| FetchError::io(&dir, e))?;
        let path = dir.join(CacheFileName { scan_time, mtime: entry.mtime, seq: entry.seq }.to_string());
        write_atomically(&path, bytes)?;
        Ok(CachedFrame { path, scan_time, ftp_mtime: entry.mtime, seq: entry.seq, size_bytes: bytes.len() as u64 })
    }

    /// Deletes the oldest frames beyond `keep`, and stale temporary files.
    /// Returns how many frames were deleted.
    pub fn prune(&self, source: &SourceId, keep: usize) -> Result<usize, FetchError> {
        let frames = self.frames(source)?;
        let excess = frames.len().saturating_sub(keep);
        for frame in &frames[..excess] {
            match fs::remove_file(&frame.path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(FetchError::io(&frame.path, e)),
            }
        }
        self.remove_stale_temporaries(source);
        Ok(excess)
    }

    /// Deletes the frames of `source` scanned after `when`: a replay gone
    /// back in time ([`crate::replay`]) mustn't show, or keep in place of
    /// older ones, scans from its future. How many went.
    pub fn forget_after(&self, source: &SourceId, when: DateTime<Utc>) -> Result<usize, FetchError> {
        let mut removed = 0;
        for frame in self.frames(source)?.iter().filter(|f| f.scan_time > when) {
            match fs::remove_file(&frame.path) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(FetchError::io(&frame.path, e)),
            }
        }
        Ok(removed)
    }

    /// When `source` was last listed on the server, if ever.
    pub fn last_checked(&self, source: &SourceId) -> Option<DateTime<Utc>> {
        let text = fs::read_to_string(self.dir(source).join(CHECKED_FILE)).ok()?;
        DateTime::from_timestamp(text.trim().parse().ok()?, 0)
    }

    /// Records that `source` was listed on the server at `when`.
    pub fn mark_checked(&self, source: &SourceId, when: DateTime<Utc>) -> Result<(), FetchError> {
        let dir = self.dir(source);
        fs::create_dir_all(&dir).map_err(|e| FetchError::io(&dir, e))?;
        write_atomically(&dir.join(CHECKED_FILE), when.timestamp().to_string().as_bytes())
    }

    fn remove_stale_temporaries(&self, source: &SourceId) {
        let Ok(entries) = fs::read_dir(self.dir(source)) else { return };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let is_tmp = entry.file_name().to_str().is_some_and(|n| n.ends_with(".tmp"));
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| now.duration_since(t).unwrap_or_default() > STALE_TMP_AGE);
            if is_tmp && old {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// The volume scan time, if `bytes` is a Level III product for `source`
/// (its WMO and product headers parse, and its product code is the
/// source's); otherwise why not.
pub fn validate_frame_bytes(source: &SourceId, bytes: &[u8]) -> Result<DateTime<Utc>, String> {
    let framed = wmo::frame(bytes).map_err(|e| e.to_string())?;
    let (header, description) = parse_headers(framed.message).map_err(|e| e.to_string())?;
    // A file fetched while tgftp was still writing it has whole headers but
    // is cut short: the message header gives the full (compressed) length.
    if (framed.message.len() as u64) < u64::from(header.length) {
        return Err(format!("truncated: {} of {} bytes", framed.message.len(), header.length));
    }
    if let Some(code) = source.product().product_code()
        && !codes_equivalent(code, description.product_code)
    {
        return Err(format!("product code {} where {} was expected", description.product_code, code));
    }
    description.volume_scan_timestamp().ok_or_else(|| "no volume scan time".to_owned())
}

/// Whether a file of product `actual` may stand in for `expected`: the same
/// code, or the legacy and super-resolution base products (94 ↔ 153
/// reflectivity, 99 ↔ 154 velocity), which archived events have one or the
/// other of depending on the year.
pub fn codes_equivalent(expected: i16, actual: i16) -> bool {
    expected == actual || matches!((expected, actual), (94, 153) | (153, 94) | (99, 154) | (154, 99))
}

#[cfg(not(target_arch = "wasm32"))]
/// Writes `bytes` to a temporary file next to `path`, flushes it to disk and
/// renames it into place.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), FetchError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("frame");
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(FetchError::io(path, e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_round_trip() {
        let scan = DateTime::from_timestamp(1_794_281_220, 0).unwrap();
        let mtime = DateTime::from_timestamp(1_794_281_280, 0).unwrap();
        let parts = CacheFileName { scan_time: scan, mtime, seq: 87 };
        let name = parts.to_string();
        assert_eq!(name, "1794281220_1794281280_0087.sn");
        assert_eq!(CacheFileName::parse(&name), Some(parts));
        for junk in [".last_check", "x.sn", "1_2.sn", "1_2_3_4.sn", "1_2_3.sn.tmp", ".1_2_3.sn.9.0.tmp"] {
            assert_eq!(CacheFileName::parse(junk), None, "{junk}");
        }
    }

    #[test]
    fn truncated_frames_are_rejected() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests");
        let source = SourceId::new("KTBW", "N0Q").unwrap();
        for name in ["fixtures/p94r0-sample.sn", "samples/sails-krtx-base.sn", "samples/sails-krtx-supp.sn"] {
            let bytes = fs::read(dir.join(name)).unwrap();
            assert!(validate_frame_bytes(&source, &bytes).is_ok(), "{name}");
            // Cut anywhere past the headers, as by a download of a file
            // tgftp is still writing.
            for keep in [bytes.len() - 1, bytes.len() / 2, 200] {
                let err = validate_frame_bytes(&source, &bytes[..keep]).unwrap_err();
                assert!(err.starts_with("truncated:"), "{name} at {keep}: {err}");
            }
        }
    }

    #[test]
    fn default_dir_ends_in_darxen() {
        assert!(default_cache_dir().ends_with("darxen"));
        assert!(default_cache_dir().is_absolute());
    }
}
