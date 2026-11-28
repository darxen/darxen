//! FFI surface for radar loops: directories of saved scans, and the playback
//! schedule shared with `darxen-render`'s GIF export.

use std::{path::Path, time::Duration};

use darxen_core::{
    animation::{FrameTiming, UniformTiming},
    radar::{classify_cuts, list_frames, CutKey},
};

use super::{annotation::frame_cut, live::LiveFrameInfo};

/// The loop found in a directory.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarDirectory {
    /// One site and product, oldest scan first (`seq` is 0).
    pub frames: Vec<LiveFrameInfo>,
    /// Files left out: not Level III, or another site or product.
    pub skipped: u32,
}

/// Lists the Level III files directly in `dir`, oldest scan first, keeping
/// the most common site and product, each with its cut (SAILS repeats).
/// Only each file's first 4 KiB is read. Not available on the web (no
/// directories).
pub fn list_radar_frames(dir: String) -> Result<RadarDirectory, String> {
    if cfg!(target_arch = "wasm32") {
        return Err(format!("{dir}: directories are not used on the web"));
    }
    let listing = list_frames(Path::new(&dir)).map_err(|e| format!("{dir}: {e}"))?;
    let keys: Vec<CutKey> = listing.frames.iter().map(|f| CutKey::from(&f.summary)).collect();
    Ok(RadarDirectory {
        frames: listing
            .frames
            .iter()
            .zip(classify_cuts(&keys))
            .map(|(f, kind)| {
                let (cut, sails_index) = frame_cut(kind);
                LiveFrameInfo {
                    path: f.path.to_string_lossy().into_owned(),
                    scan_time_epoch: f.summary.volume_scan_epoch,
                    seq: 0,
                    cut,
                    sails_index,
                }
            })
            .collect(),
        skipped: listing.skipped as u32,
    })
}

/// Display time per frame in milliseconds, oldest first: `frame_ms` each and
/// `last_dwell_ms` for the newest (`darxen_core::animation::UniformTiming`).
#[flutter_rust_bridge::frb(sync)]
pub fn uniform_frame_durations_ms(
    scan_times: Vec<i64>,
    frame_ms: u32,
    last_dwell_ms: u32,
) -> Vec<u32> {
    let timing = UniformTiming {
        frame: Duration::from_millis(frame_ms.into()),
        last_dwell: Duration::from_millis(last_dwell_ms.into()),
    };
    timing
        .durations(&scan_times)
        .into_iter()
        .map(|d| d.as_millis() as u32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_follow_the_core_schedule() {
        assert_eq!(
            uniform_frame_durations_ms(vec![1, 2, 3], 250, 1500),
            [250, 250, 1500]
        );
        assert!(uniform_frame_durations_ms(vec![], 250, 1500).is_empty());
    }

    #[test]
    fn lists_a_directory() {
        let fixtures = format!(
            "{}/../../crates/darxen_core/tests/fixtures",
            env!("CARGO_MANIFEST_DIR")
        );
        let dir = list_radar_frames(fixtures).unwrap();
        assert_eq!(
            dir.frames.len(),
            1,
            "one p94 and one TDWR scan: the newest group wins the tie"
        );
        assert!(dir.frames[0].path.ends_with("tdwr-base-48nmi-sample.last"));
        assert_eq!(dir.skipped, 2, "the other scan and states.shp");
        assert!(list_radar_frames("/nonexistent".into()).is_err());
    }

    #[test]
    fn a_directory_marks_its_sails_repeats() {
        use super::super::annotation::FrameCut;
        let samples = format!("{}/../../crates/darxen_core/tests/samples", env!("CARGO_MANIFEST_DIR"));
        let dir = std::env::temp_dir().join(format!("darxen-sails-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["sails-krtx-base.sn", "sails-krtx-supp.sn"] {
            std::fs::copy(format!("{samples}/{name}"), dir.join(name)).unwrap();
        }
        let listed = list_radar_frames(dir.to_string_lossy().into_owned()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let cuts: Vec<_> = listed.frames.iter().map(|f| (f.cut, f.sails_index)).collect();
        assert_eq!(cuts, [(FrameCut::Base, 0), (FrameCut::Supplemental, 1)]);
    }
}
