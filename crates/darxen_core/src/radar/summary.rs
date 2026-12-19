//! Cheap, header-only reads, for listing many files without decoding them.

use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use super::{ParseError, parse_headers, product_info::product_info, wmo};

/// Bytes read from each file by [`list_frames`]: enough for any preamble
/// plus the Message Header and PDB.
pub const SUMMARY_READ_BYTES: usize = 4096;

/// What a Level III file holds, from its headers alone.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameSummary {
    /// Radar identifier from the AWIPS ID (e.g. `TBW`), or `"UNKNOWN"`.
    pub site_id: String,
    /// Radar latitude, decimal degrees.
    pub site_lat: f64,
    /// Radar longitude, decimal degrees (negative = west).
    pub site_lon: f64,
    pub product_code: i16,
    /// Volume scan start, Unix seconds (UTC); 0 if the date is invalid.
    /// For an elevation product this is the cut's own start: a SAILS
    /// repeat carries a later time than its volume's base cut.
    pub volume_scan_epoch: i64,
    /// Volume coverage pattern (HW18).
    pub vcp: i16,
    /// Volume scan number (HW20, 1–80, rolls over).
    pub volume_scan_number: u16,
    /// Elevation number within the volume (HW29): a SAILS repeat of the
    /// lowest tilt has a higher number than the tilt's first cut.
    pub elevation_number: u16,
    /// Elevation angle (HW30 ÷ 10); `None` for the whole-volume grids and
    /// for products the table doesn't list, which may not be
    /// elevation-based.
    pub elevation_deg: Option<f32>,
}

/// Reads a file's preamble, Message Header and PDB, without decompressing or
/// decoding the payload. `bytes` may be just the start of the file
/// ([`SUMMARY_READ_BYTES`] is enough).
pub fn parse_summary(bytes: &[u8]) -> Result<FrameSummary, ParseError> {
    let framed = wmo::frame(bytes)?;
    let (_, pdb) = parse_headers(framed.message)?;
    Ok(FrameSummary {
        site_id: awips_site_id(framed.wmo_header().and_then(|h| h.awips_id).as_deref()),
        site_lat: pdb.latitude_deg(),
        site_lon: pdb.longitude_deg(),
        product_code: pdb.product_code,
        volume_scan_epoch: pdb.volume_scan_timestamp().map_or(0, |t| t.timestamp()),
        vcp: pdb.vcp,
        volume_scan_number: pdb.volume_scan_number,
        elevation_number: pdb.elevation_number,
        elevation_deg: product_info(pdb.product_code)
            .filter(|p| !p.family.is_whole_volume())
            .map(|_| f32::from(pdb.p3 as i16) / 10.0),
    })
}

/// `N0QTBW` → `TBW`; `UNKNOWN` without one.
pub(crate) fn awips_site_id(awips_id: Option<&str>) -> String {
    awips_id
        .and_then(|id| id.get(3..))
        .filter(|id| !id.is_empty())
        .unwrap_or("UNKNOWN")
        .to_owned()
}

/// The summary of the file at `path`, reading only its first
/// [`SUMMARY_READ_BYTES`]; `Ok(None)` when it isn't a Level III product.
pub fn read_summary(path: &Path) -> io::Result<Option<FrameSummary>> {
    let mut head = vec![0u8; SUMMARY_READ_BYTES];
    let mut file = File::open(path)?;
    let mut filled = 0;
    while filled < head.len() {
        match file.read(&mut head[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(parse_summary(&head[..filled]).ok())
}

/// One file of a [`FrameListing`].
#[derive(Debug, Clone, PartialEq)]
pub struct ListedFrame {
    pub path: PathBuf,
    pub summary: FrameSummary,
}

/// The loop in a directory of Level III files.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameListing {
    /// One site and product, oldest scan first.
    pub frames: Vec<ListedFrame>,
    /// Files left out: not Level III, or another site or product.
    pub skipped: usize,
}

/// Lists the Level III files directly in `dir` (not recursively), oldest
/// scan first, keeping only the most common site and product so the result
/// plays as one loop (ties go to the group with the newest scan).
pub fn list_frames(dir: &Path) -> io::Result<FrameListing> {
    let mut listed = Vec::new();
    let mut skipped = 0;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        match read_summary(&path) {
            Ok(Some(summary)) => listed.push(ListedFrame { path, summary }),
            Ok(None) | Err(_) => skipped += 1,
        }
    }

    let mut groups: HashMap<(String, i16), (usize, i64)> = HashMap::new();
    for frame in &listed {
        let key = (frame.summary.site_id.clone(), frame.summary.product_code);
        let group = groups.entry(key).or_default();
        group.0 += 1;
        group.1 = group.1.max(frame.summary.volume_scan_epoch);
    }
    let Some(best) = groups
        .into_iter()
        .max_by_key(|(_, (count, newest))| (*count, *newest))
        .map(|(key, _)| key)
    else {
        return Ok(FrameListing {
            frames: Vec::new(),
            skipped,
        });
    };
    let total = listed.len();
    listed.retain(|f| f.summary.site_id == best.0 && f.summary.product_code == best.1);
    listed.sort_by(|a, b| {
        (a.summary.volume_scan_epoch, &a.path).cmp(&(b.summary.volume_scan_epoch, &b.path))
    });
    Ok(FrameListing {
        skipped: skipped + total - listed.len(),
        frames: listed,
    })
}
