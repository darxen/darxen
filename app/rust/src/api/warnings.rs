//! Storm-based warning polygons for the app's warning layer
//! (`app/lib/src/warning_feed.dart`, `app/lib/widgets/warning_painter.dart`).
//!
//! As with `web_live.rs`, the pure parts live here and the fetching is the
//! app's: Dart fetches the NWS API (or IEM) on every platform, hands the
//! JSON to a [`WarningSet`], and asks it what was in effect at each frame's
//! scan time.

use darxen_core::{
    overlay::{MapExtent, RadarProjection},
    radar::graphic::Point,
    warnings::{self, Warning, WarningSource, WarningTimeline},
};
use darxen_fetch::chrono::DateTime;
use flutter_rust_bridge::frb;

/// The warning messages fetched so far, replayed by time.
#[frb(opaque)]
#[derive(Default)]
pub struct WarningSet {
    timeline: WarningTimeline,
}

/// One warning polygon to draw at a frame's time.
#[derive(Debug, Clone, PartialEq)]
pub struct WarningShape {
    /// The event: `KTAE.TO.W.0056.2026`.
    pub key: String,
    /// VTEC phenomenon code: `TO`.
    pub phenomenon: String,
    /// `Tornado Warning`.
    pub event: String,
    /// For counts: `tornado`, `severe`.
    pub short_name: String,
    /// Draw order: higher on top.
    pub severity: u8,
    /// Outline colour, `0xAARRGGBB`.
    pub color: u32,
    pub width_px: f32,
    /// Fill opacity, 0 for none.
    pub fill_alpha: f32,
    /// The ring around the radar, `[x0, y0, x1, y1, …]` km, x east, y north.
    pub ring_km: Vec<f32>,
    pub headline: Option<String>,
    pub expires_epoch: i64,
    /// `NWS` or `IEM`: the feed the polygon came from.
    pub source: String,
}

/// A warning's details, for the sheet a tap opens.
#[derive(Debug, Clone, PartialEq)]
pub struct WarningDetail {
    pub key: String,
    pub phenomenon: String,
    pub event: String,
    /// `KTAE`.
    pub office: String,
    /// `NWS Tallahassee FL`, when given.
    pub sender_name: Option<String>,
    pub headline: Option<String>,
    pub description: String,
    pub instruction: Option<String>,
    /// The message's VTEC string.
    pub vtec: String,
    /// `NEW`, `CON`…
    pub action: String,
    /// `moving NE at 37 mph`.
    pub motion: Option<String>,
    /// `Tornado: radar indicated`, `Hail: 1.00 in`…
    pub tags: Vec<String>,
    pub issued_epoch: i64,
    /// When this message was sent.
    pub sent_epoch: i64,
    pub expires_epoch: i64,
    pub source: String,
}

fn source_name(source: WarningSource) -> String {
    match source {
        WarningSource::Nws => "NWS".into(),
        WarningSource::Iem => "IEM".into(),
    }
}

fn argb([r, g, b, a]: [u8; 4]) -> u32 {
    u32::from_be_bytes([a, r, g, b])
}

fn at(epoch_secs: i64) -> Result<DateTime<darxen_fetch::chrono::Utc>, String> {
    DateTime::from_timestamp(epoch_secs, 0).ok_or_else(|| format!("time out of range: {epoch_secs}"))
}

fn projection(site_lat: f64, site_lon: f64) -> Result<RadarProjection, String> {
    RadarProjection::new(site_lat, site_lon, MapExtent::Hemisphere).map_err(|e| e.to_string())
}

impl WarningSet {
    #[frb(sync)]
    pub fn new() -> WarningSet {
        WarningSet::default()
    }

    /// Adds an NWS API alerts page. Returns the next page's URL, if any.
    pub fn ingest_nws(&mut self, json: String) -> Result<Option<String>, String> {
        let (messages, next) = warnings::parse_nws_alerts(&json).map_err(|e| e.to_string())?;
        self.timeline.extend(messages);
        Ok(next)
    }

    /// Adds an IEM `sbw.geojson` snapshot.
    pub fn ingest_iem(&mut self, json: String) -> Result<(), String> {
        let messages = warnings::parse_iem_sbw(&json).map_err(|e| e.to_string())?;
        self.timeline.extend(messages);
        Ok(())
    }

    /// Forgets events that ended before `epoch_secs`.
    #[frb(sync)]
    pub fn prune_before(&mut self, epoch_secs: i64) -> Result<(), String> {
        self.timeline.prune_before(at(epoch_secs)?);
        Ok(())
    }

    /// How many messages are held.
    #[frb(sync)]
    pub fn message_count(&self) -> u32 {
        self.timeline.len() as u32
    }

    /// The polygons in effect at `epoch_secs`, around a radar, least severe
    /// first.
    #[frb(sync)]
    pub fn active_at(&self, epoch_secs: i64, site_lat: f64, site_lon: f64) -> Result<Vec<WarningShape>, String> {
        let projection = projection(site_lat, site_lon)?;
        Ok(self.timeline.active_at(at(epoch_secs)?).into_iter().map(|w| shape(w, &projection)).collect())
    }

    /// The most severe warning in effect at `epoch_secs` whose polygon holds
    /// (`x_km`, `y_km`) from the radar.
    #[frb(sync)]
    pub fn hit_test(
        &self,
        epoch_secs: i64,
        site_lat: f64,
        site_lon: f64,
        x_km: f32,
        y_km: f32,
    ) -> Result<Option<WarningDetail>, String> {
        let projection = projection(site_lat, site_lon)?;
        let active = self.timeline.active_at(at(epoch_secs)?);
        Ok(active.into_iter().rev().find(|w| w.contains(&projection, Point::new(x_km, y_km))).map(detail))
    }
}

fn shape(w: &Warning, projection: &RadarProjection) -> WarningShape {
    let style = w.style();
    WarningShape {
        key: w.key.to_string(),
        phenomenon: w.phenomenon.code().to_owned(),
        event: w.phenomenon.event_name().to_owned(),
        short_name: w.phenomenon.short_name().to_owned(),
        severity: w.phenomenon.severity(),
        color: argb(style.color),
        width_px: style.width_px,
        fill_alpha: style.fill_alpha,
        ring_km: w.project(projection).into_iter().flat_map(|p| [p.x_km, p.y_km]).collect(),
        headline: w.headline.clone(),
        expires_epoch: w.expires.timestamp(),
        source: source_name(w.source),
    }
}

fn detail(w: &Warning) -> WarningDetail {
    WarningDetail {
        key: w.key.to_string(),
        phenomenon: w.phenomenon.code().to_owned(),
        event: w.phenomenon.event_name().to_owned(),
        office: w.office.clone(),
        sender_name: w.sender_name.clone(),
        headline: w.headline.clone(),
        description: w.description.clone(),
        instruction: w.instruction.clone(),
        vtec: w.vtec.clone(),
        action: w.action.code().to_owned(),
        motion: w.motion.as_ref().map(|m| m.describe()),
        tags: w.tags.lines(),
        issued_epoch: w.issued.timestamp(),
        sent_epoch: w.sent.timestamp(),
        expires_epoch: w.expires.timestamp(),
        source: source_name(w.source),
    }
}

/// The NWS URL for the in-scope warnings sent between two times (Unix
/// seconds), the first page of a history fetch.
#[frb(sync)]
pub fn nws_warning_history_url(start_epoch: i64, end_epoch: i64) -> Result<String, String> {
    Ok(warnings::nws_history_url(at(start_epoch)?, at(end_epoch)?))
}

/// The NWS URL for the in-scope warnings in effect now.
#[frb(sync)]
pub fn nws_active_warnings_url() -> String {
    warnings::nws_active_url()
}

/// The IEM URL for the polygons in effect at a time.
#[frb(sync)]
pub fn iem_warnings_url(epoch_secs: i64) -> Result<String, String> {
    Ok(warnings::iem_sbw_url(at(epoch_secs)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/darxen_core/tests/fixtures/warnings/");
        std::fs::read_to_string(format!("{dir}{name}")).unwrap()
    }

    /// KEVX, Red Bay FL.
    const KEVX: (f64, f64) = (30.565, -85.922);

    #[test]
    fn shapes_and_hits_at_a_frame_time() {
        let mut set = WarningSet::new();
        assert_eq!(set.ingest_nws(fixture("nws_tor_ktae_20261130.json")).unwrap(), None);
        assert_eq!(set.message_count(), 3);
        let issued = 1_795_998_180; // 2026-11-30T00:23:00Z
        assert!(set.active_at(issued - 60, KEVX.0, KEVX.1).unwrap().is_empty());
        let shapes = set.active_at(issued, KEVX.0, KEVX.1).unwrap();
        let [tor] = &shapes[..] else { panic!("{shapes:?}") };
        assert_eq!((tor.key.as_str(), tor.phenomenon.as_str(), tor.short_name.as_str()), ("KTAE.TO.W.0056.2026", "TO", "tornado"));
        assert_eq!(tor.color, 0xFFFF2020);
        assert_eq!((tor.width_px, tor.fill_alpha, tor.source.as_str()), (2.5, 0.0, "NWS"));
        assert_eq!(tor.ring_km.len(), 18);
        let n = tor.ring_km.len() as f32 / 2.0;
        let cx = tor.ring_km.iter().step_by(2).sum::<f32>() / n;
        let cy = tor.ring_km.iter().skip(1).step_by(2).sum::<f32>() / n;
        let hit = set.hit_test(issued, KEVX.0, KEVX.1, cx, cy).unwrap().expect("inside the polygon");
        assert_eq!((hit.office.as_str(), hit.action.as_str()), ("KTAE", "NEW"));
        assert_eq!(hit.motion.as_deref(), Some("moving ENE at 37 mph"));
        assert_eq!(hit.tags, ["Tornado: radar indicated"]);
        assert!(hit.description.contains("Panama City"));
        assert!(set.hit_test(issued, KEVX.0, KEVX.1, cx + 100.0, cy).unwrap().is_none());
        // Cancelled at 00:45.
        assert!(set.active_at(issued + 22 * 60, KEVX.0, KEVX.1).unwrap().is_empty());
        set.prune_before(issued + 23 * 60).unwrap();
        assert_eq!(set.message_count(), 0);
    }

    #[test]
    fn iem_snapshots_and_pages() {
        let mut set = WarningSet::new();
        set.ingest_iem(fixture("iem_sbw_20261130T0030Z.json")).unwrap();
        let shapes = set.active_at(1_795_998_600, KEVX.0, KEVX.1).unwrap();
        assert_eq!(shapes.iter().map(|s| s.phenomenon.as_str()).collect::<Vec<_>>(), ["MA", "TO"], "tornado on top");
        assert!(shapes.iter().all(|s| s.source == "IEM"));
        let next = set.ingest_nws(fixture("nws_history_page1.json")).unwrap();
        assert!(next.unwrap().contains("cursor="));
        assert!(set.ingest_nws("{}".into()).is_err());
        assert!(nws_warning_history_url(0, 60).unwrap().starts_with("https://api.weather.gov/alerts?start=1970-01-01T00:00:00Z"));
        assert!(iem_warnings_url(0).unwrap().ends_with("ts=1970-01-01T00:00Z"));
        assert!(nws_active_warnings_url().contains("event=Tornado%20Warning"));
    }
}
