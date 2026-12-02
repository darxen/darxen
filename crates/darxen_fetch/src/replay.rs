//! Replaying an archived event as if it were happening now: which event
//! ([`ReplayEvent`], from `DARXEN_ARCHIVE=<root>/<slug>`) and what time it is
//! ([`SimClock`], from `DARXEN_CLOCK=<RFC 3339>[@<speed>x]`).
//!
//! The process has one replay mode. It is read from the environment on
//! first use, or set before that with [`configure`] (the app passes its
//! `--dart-define`s this way). With an event and no clock, time stands
//! still at the event's focus.
//!
//! Everything that asks for "now" when deciding what data is current goes
//! through [`now`]: the cache ([`crate::RadarCache`]), the fallback
//! remote's backoff, the app's bridge. The monitor sleeps
//! [`real_duration`] of a simulated wait.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::archive::{self, EVENT_JSON};

/// The variables read on first use.
pub const ARCHIVE_ENV: &str = "DARXEN_ARCHIVE";
pub const CLOCK_ENV: &str = "DARXEN_CLOCK";

/// An event directory written by `darxen-archive fetch`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayEvent {
    pub dir: PathBuf,
    pub slug: String,
    pub title: String,
    /// ICAO ids, upper case, the first the default.
    pub sites: Vec<String>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub focus: DateTime<Utc>,
}

impl ReplayEvent {
    /// Reads `<dir>/event.json`.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join(EVENT_JSON);
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("{}: {e} (fetch the event with `darxen-archive fetch`)", path.display()))?;
        let json: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let field = |key: &str| json[key].as_str().ok_or_else(|| format!("{}: no {key}", path.display()));
        let time = |key: &str| {
            field(key).and_then(|t| archive::parse_time(t).ok_or_else(|| format!("{}: bad {key} {t:?}", path.display())))
        };
        let sites: Vec<String> = json["sites"]
            .as_array()
            .map(|s| s.iter().filter_map(|v| v.as_str()).map(|s| s.to_ascii_uppercase()).collect())
            .unwrap_or_default();
        if sites.is_empty() {
            return Err(format!("{}: no sites", path.display()));
        }
        let start = time("start")?;
        let end = time("end")?;
        Ok(ReplayEvent {
            dir: dir.to_owned(),
            slug: field("slug")?.to_owned(),
            title: json["title"].as_str().unwrap_or_default().to_owned(),
            sites,
            start,
            end,
            focus: time("focus").unwrap_or(start + (end - start) / 2),
        })
    }

    /// Whether the event has `site` (any case).
    pub fn has_site(&self, site: &str) -> bool {
        self.sites.iter().any(|s| s.eq_ignore_ascii_case(site))
    }
}

/// A simulated clock: `anchor` at the real time `real_anchor`, advancing
/// `speed` times as fast (0: stopped).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimClock {
    pub anchor: DateTime<Utc>,
    pub real_anchor: DateTime<Utc>,
    pub speed: f64,
}

impl SimClock {
    /// `2024-10-09T21:10Z` (stopped there) or `2024-10-09T21:10Z@10x`
    /// (advancing ten times as fast), anchored at `real_now`.
    pub fn parse(spec: &str, real_now: DateTime<Utc>) -> Result<Self, String> {
        let spec = spec.trim();
        let (time, speed) = match spec.split_once('@') {
            Some((time, speed)) => {
                let speed = speed.trim().trim_end_matches(['x', 'X']);
                let speed: f64 = speed.parse().map_err(|_| format!("{CLOCK_ENV}={spec}: bad speed, expected like @10x"))?;
                if !speed.is_finite() || speed < 0.0 {
                    return Err(format!("{CLOCK_ENV}={spec}: the speed must be 0 or more"));
                }
                (time, speed)
            }
            None => (spec, 0.0),
        };
        let anchor = archive::parse_time(time).ok_or_else(|| format!("{CLOCK_ENV}={spec}: bad time, expected RFC 3339"))?;
        Ok(SimClock { anchor, real_anchor: real_now, speed })
    }

    pub fn stopped(anchor: DateTime<Utc>, real_now: DateTime<Utc>) -> Self {
        SimClock { anchor, real_anchor: real_now, speed: 0.0 }
    }

    /// The simulated time at the real time `real`.
    pub fn at(&self, real: DateTime<Utc>) -> DateTime<Utc> {
        let elapsed = (real - self.real_anchor).num_milliseconds() as f64 * self.speed;
        self.anchor + chrono::Duration::milliseconds(elapsed as i64)
    }
}

/// The process's replay mode.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Replay {
    pub event: Option<ReplayEvent>,
    pub clock: Option<SimClock>,
}

impl Replay {
    /// From an event directory and a clock spec, either optional.
    pub fn new(archive: Option<&Path>, clock: Option<&str>, real_now: DateTime<Utc>) -> Result<Self, String> {
        let event = archive.map(ReplayEvent::load).transpose()?;
        let clock = match (clock.filter(|c| !c.trim().is_empty()), &event) {
            (Some(spec), _) => Some(SimClock::parse(spec, real_now)?),
            (None, Some(event)) => Some(SimClock::stopped(event.focus, real_now)),
            (None, None) => None,
        };
        Ok(Replay { event, clock })
    }

    fn from_env() -> Self {
        let archive = std::env::var(ARCHIVE_ENV).ok().filter(|a| !a.trim().is_empty());
        let clock = std::env::var(CLOCK_ENV).ok();
        match Replay::new(archive.as_deref().map(Path::new), clock.as_deref(), Utc::now()) {
            Ok(replay) => replay,
            // A replay asked for and broken must not quietly become live data.
            Err(e) => panic!("{e}"),
        }
    }

    pub fn now(&self) -> DateTime<Utc> {
        match self.clock {
            Some(clock) => clock.at(Utc::now()),
            None => Utc::now(),
        }
    }
}

static REPLAY: OnceLock<Replay> = OnceLock::new();

/// Sets the replay mode before anything reads it. Fails if it was already
/// set (or read) differently.
pub fn configure(archive: Option<&Path>, clock: Option<&str>) -> Result<&'static Replay, String> {
    let wanted = Replay::new(archive, clock, Utc::now())?;
    let set = REPLAY.get_or_init(|| wanted.clone());
    // The clock's real anchor differs by the call; compare the rest.
    let same = set.event == wanted.event
        && set.clock.map(|c| (c.anchor, c.speed)) == wanted.clock.map(|c| (c.anchor, c.speed));
    if same { Ok(set) } else { Err("the replay mode was already set".into()) }
}

/// The replay mode: as configured, else from the environment.
pub fn current() -> &'static Replay {
    REPLAY.get_or_init(Replay::from_env)
}

/// Now, by the simulated clock when there is one.
pub fn now() -> DateTime<Utc> {
    current().now()
}

/// The event being replayed, if any.
pub fn event() -> Option<&'static ReplayEvent> {
    current().event.as_ref()
}

/// The real time to wait for `simulated` to pass: shorter at a higher
/// speed; as long when the clock is real or stopped.
pub fn real_duration(simulated: Duration) -> Duration {
    match current().clock {
        Some(SimClock { speed, .. }) if speed > 0.0 => simulated.div_f64(speed),
        _ => simulated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        archive::parse_time(s).unwrap()
    }

    #[test]
    fn clock_specs() {
        let real = at("2026-12-02T08:00:00Z");
        let stopped = SimClock::parse("2024-10-09T21:10Z", real).unwrap();
        assert_eq!(stopped.at(real + chrono::Duration::minutes(5)), at("2024-10-09T21:10Z"));
        let fast = SimClock::parse("2024-10-09T21:10:00Z@10x", real).unwrap();
        assert_eq!(fast.at(real + chrono::Duration::minutes(1)), at("2024-10-09T21:20Z"));
        assert_eq!(SimClock::parse("2024-10-09T21:10Z@1", real).unwrap().speed, 1.0);
        for bad in ["yesterday", "2024-10-09T21:10Z@fast", "2024-10-09T21:10Z@-2x"] {
            assert!(SimClock::parse(bad, real).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_event_without_a_clock_stops_at_its_focus() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(EVENT_JSON),
            r#"{"slug":"milton-2024","title":"Milton","sites":["KMLB","ktbw"],
               "start":"2024-10-09T20:30:00Z","end":"2024-10-10T03:00:00Z","focus":"2024-10-09T21:10:00Z"}"#,
        )
        .unwrap();
        let real = at("2026-12-02T08:00:00Z");
        let replay = Replay::new(Some(dir.path()), None, real).unwrap();
        let event = replay.event.as_ref().unwrap();
        assert_eq!((event.slug.as_str(), event.sites.clone()), ("milton-2024", vec!["KMLB".to_owned(), "KTBW".to_owned()]));
        assert!(event.has_site("ktbw") && !event.has_site("KTLX"));
        assert_eq!(replay.clock, Some(SimClock::stopped(at("2024-10-09T21:10Z"), real)));
        let later = Replay::new(Some(dir.path()), Some("2024-10-09T22:00Z@2x"), real).unwrap();
        assert_eq!(later.clock.unwrap().speed, 2.0);
        assert!(Replay::new(Some(&dir.path().join("missing")), None, real).is_err());
        assert_eq!(Replay::new(None, None, real).unwrap(), Replay::default());
    }
}
