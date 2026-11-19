//! FFI surface for radar loops: directories of saved scans, and the playback
//! schedule shared with `darxen-render`'s GIF export.

use std::{path::Path, time::Duration};

use darxen_core::{
    animation::{FrameTiming, UniformTiming},
    radar::list_frames,
};

use super::live::LiveFrameInfo;

/// The loop found in a directory.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarDirectory {
    /// One site and product, oldest scan first (`seq` is 0).
    pub frames: Vec<LiveFrameInfo>,
    /// Files left out: not Level III, or another site or product.
    pub skipped: u32,
}

/// Lists the Level III files directly in `dir`, oldest scan first, keeping
/// the most common site and product. Only each file's first 4 KiB is read.
pub fn list_radar_frames(dir: String) -> Result<RadarDirectory, String> {
    let listing = list_frames(Path::new(&dir)).map_err(|e| format!("{dir}: {e}"))?;
    Ok(RadarDirectory {
        frames: listing
            .frames
            .into_iter()
            .map(|f| LiveFrameInfo {
                path: f.path.to_string_lossy().into_owned(),
                scan_time_epoch: f.summary.volume_scan_epoch,
                seq: 0,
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
}
