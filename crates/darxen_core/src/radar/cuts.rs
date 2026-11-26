//! Which frames of a loop are SAILS / MESO-SAILS supplemental cuts.
//!
//! With SAILS a radar repeats its lowest tilt once (SAILS) or up to three
//! times (MESO-SAILS) in the middle of each volume. The repeats arrive in
//! the same directory as the tilt's first cut, with the same volume scan
//! number and angle, but a higher elevation number (PDB HW29) and their own
//! start time: KRTX in VCP 215 writes its 0.5° cut as elevation 1, then
//! again as elevation 7 about 3.5 minutes later.

use std::collections::HashMap;

/// The header fields [`classify_cuts`] reads, one per frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutKey {
    /// The cut's start, Unix seconds.
    pub scan_epoch: i64,
    pub vcp: i16,
    /// HW20, 1–80, rolling over.
    pub volume_scan_number: u16,
    /// HW29.
    pub elevation_number: u16,
    /// `None` for products that aren't elevation-based.
    pub elevation_deg: Option<f32>,
}

impl From<&super::FrameSummary> for CutKey {
    fn from(s: &super::FrameSummary) -> Self {
        CutKey {
            scan_epoch: s.volume_scan_epoch,
            vcp: s.vcp,
            volume_scan_number: s.volume_scan_number,
            elevation_number: s.elevation_number,
            elevation_deg: s.elevation_deg,
        }
    }
}

impl From<&super::RadarMetadata> for CutKey {
    fn from(m: &super::RadarMetadata) -> Self {
        CutKey {
            scan_epoch: m.volume_scan_epoch,
            vcp: m.vcp,
            volume_scan_number: m.volume_scan_number,
            elevation_number: m.elevation_number,
            elevation_deg: m.elevation_deg,
        }
    }
}

/// What one frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CutKind {
    /// The tilt's first (or only) cut in its volume.
    Base,
    /// A repeat within the same volume: 1 for SAILS, up to 3 for MESO-SAILS.
    Supplemental { index: u8 },
    /// Can't tell: no elevation, or nothing to compare against.
    Unknown,
}

/// Frames of one volume are within this of each other (a volume takes
/// 4–10 min; volume numbers repeat after 80 volumes, hours later).
const VOLUME_SPAN_SECS: i64 = 15 * 60;

/// Classifies each frame of a loop (any order; the result is in `frames`'
/// order).
///
/// Frames are grouped by VCP and angle (to 0.1°). Within a group the lowest
/// elevation number seen is the tilt's first cut, and a frame with a higher
/// one is a supplemental cut, numbered by start time within its volume.
/// Comparing against the whole window keeps a repeat recognised after its
/// base cut has scrolled out. A lone frame in its group is [`CutKind::Unknown`]:
/// there is nothing to compare it with.
pub fn classify_cuts(frames: &[CutKey]) -> Vec<CutKind> {
    let group_of = |f: &CutKey| f.elevation_deg.map(|deg| (f.vcp, (deg * 10.0).round() as i32));
    let mut groups: HashMap<(i16, i32), (usize, u16)> = HashMap::new();
    for frame in frames {
        if let Some(group) = group_of(frame) {
            let entry = groups.entry(group).or_insert((0, u16::MAX));
            entry.0 += 1;
            entry.1 = entry.1.min(frame.elevation_number);
        }
    }
    let base_number = |f: &CutKey| group_of(f).map(|g| groups[&g]);
    frames
        .iter()
        .map(|frame| match base_number(frame) {
            None | Some((1, _)) => CutKind::Unknown,
            Some((_, base)) if frame.elevation_number <= base => CutKind::Base,
            Some((_, base)) => {
                // Earlier repeats in the same group and volume.
                let earlier = frames
                    .iter()
                    .filter(|other| {
                        group_of(other) == group_of(frame)
                            && other.elevation_number > base
                            && other.volume_scan_number == frame.volume_scan_number
                            && other.scan_epoch < frame.scan_epoch
                            && frame.scan_epoch - other.scan_epoch <= VOLUME_SPAN_SECS
                    })
                    .count();
                CutKind::Supplemental {
                    index: u8::try_from(earlier + 1).unwrap_or(u8::MAX),
                }
            }
        })
        .collect()
}
