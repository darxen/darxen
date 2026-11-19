//! How long each frame of a radar loop is shown.
//!
//! The app's loop player and `darxen-render`'s GIF export both take their
//! delays from a [`FrameTiming`], so a loop plays the same everywhere.

use std::time::Duration;

/// Display durations for a loop's frames.
pub trait FrameTiming {
    /// One duration per frame, oldest first, for frames scanned at
    /// `scan_times` (Unix seconds, oldest first).
    fn durations(&self, scan_times: &[i64]) -> Vec<Duration>;
}

/// Every frame for [`frame`](Self::frame), the newest for
/// [`last_dwell`](Self::last_dwell), so the loop pauses on the latest scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UniformTiming {
    pub frame: Duration,
    pub last_dwell: Duration,
}

impl Default for UniformTiming {
    fn default() -> Self {
        Self {
            frame: Duration::from_millis(250),
            last_dwell: Duration::from_millis(1500),
        }
    }
}

impl FrameTiming for UniformTiming {
    fn durations(&self, scan_times: &[i64]) -> Vec<Duration> {
        let mut durations = vec![self.frame; scan_times.len()];
        if let Some(last) = durations.last_mut() {
            *last = self.last_dwell;
        }
        durations
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_timing_dwells_on_the_newest_frame() {
        let timing = UniformTiming::default();
        let ms = Duration::from_millis;
        assert!(timing.durations(&[]).is_empty());
        assert_eq!(
            timing.durations(&[100]),
            [ms(1500)],
            "a single frame is the newest"
        );
        assert_eq!(
            timing.durations(&[100, 400, 700]),
            [ms(250), ms(250), ms(1500)]
        );
        let custom = UniformTiming {
            frame: ms(100),
            last_dwell: ms(900),
        };
        assert_eq!(custom.durations(&[1, 2]), [ms(100), ms(900)]);
    }
}
