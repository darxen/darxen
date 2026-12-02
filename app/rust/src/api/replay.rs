//! Replaying an archived event as if live (`darxen_fetch::replay`): the app
//! passes its `DARXEN_ARCHIVE` and `DARXEN_CLOCK` defines here before
//! anything else touches the network, and reads the simulated clock back
//! (`app/lib/src/clock.dart`). Desktop and Android only: on the web, live
//! data comes through `WebLiveWatch`, which has no replay yet.

use flutter_rust_bridge::frb;

/// The event being replayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayInfo {
    /// `milton-2024`.
    pub slug: String,
    /// `Hurricane Milton: Fort Pierce tornado and landfall`.
    pub title: String,
    /// ICAO ids, the first the one to open.
    pub sites: Vec<String>,
    pub focus_epoch: i64,
}

/// The simulated clock: `anchor_ms` at the real time `real_anchor_ms`,
/// advancing `speed` times as fast (0: stopped).
#[derive(Debug, Clone, PartialEq)]
pub struct SimClockInfo {
    pub anchor_ms: i64,
    pub real_anchor_ms: i64,
    pub speed: f64,
}

/// What the replay mode is.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayMode {
    pub event: Option<ReplayInfo>,
    pub clock: Option<SimClockInfo>,
}

/// Sets the replay mode: an event directory (`<root>/<slug>`) and a clock
/// (`2024-10-09T21:10Z`, `…@10x`), either empty for none. Call it once,
/// first.
#[frb(sync)]
pub fn configure_replay(archive: String, clock: String) -> Result<ReplayMode, String> {
    #[cfg(target_arch = "wasm32")]
    {
        if archive.trim().is_empty() && clock.trim().is_empty() {
            return Ok(ReplayMode { event: None, clock: None });
        }
        Err("archive replay is not available on the web".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::path::Path;
        let archive = archive.trim();
        let replay = darxen_fetch::replay::configure(
            (!archive.is_empty()).then(|| Path::new(archive)),
            Some(clock.as_str()).filter(|c| !c.trim().is_empty()),
        )?;
        Ok(ReplayMode {
            event: replay.event.as_ref().map(|e| ReplayInfo {
                slug: e.slug.clone(),
                title: e.title.clone(),
                sites: e.sites.clone(),
                focus_epoch: e.focus.timestamp(),
            }),
            clock: replay.clock.map(|c| SimClockInfo {
                anchor_ms: c.anchor.timestamp_millis(),
                real_anchor_ms: c.real_anchor.timestamp_millis(),
                speed: c.speed,
            }),
        })
    }
}

/// Now, by the replay's clock (the real time without one), Unix ms.
#[frb(sync)]
pub fn now_epoch_ms() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        darxen_fetch::chrono::Utc::now().timestamp_millis()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        darxen_fetch::replay::now().timestamp_millis()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_replay_is_the_real_clock() {
        // The process's mode is set once; tests share it, so only the
        // empty mode is configured here.
        let mode = configure_replay(String::new(), String::new()).unwrap();
        assert_eq!(mode, ReplayMode { event: None, clock: None });
        let now = darxen_fetch::chrono::Utc::now().timestamp_millis();
        assert!((now_epoch_ms() - now).abs() < 5_000);
        assert!(configure_replay("/nonexistent/event".into(), String::new()).is_err());
    }
}
