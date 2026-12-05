//! NWS storm-based warnings: tornado, severe thunderstorm, flash flood,
//! extreme wind, snow squall and special marine warning polygons.
//!
//! Two GeoJSON feeds are read:
//!
//! * the NWS API (`https://api.weather.gov/alerts`), one feature per
//!   message: the issue (`NEW`), each update (`CON`, `EXT`…), and the
//!   cancel or expiry ([`parse_nws_alerts`]);
//! * the Iowa Environmental Mesonet's `sbw.geojson`, the polygons in effect
//!   at one time ([`parse_iem_sbw`]), the fallback and archive.
//!
//! A [`WarningTimeline`] replays the messages: at any time it gives the
//! polygon each warning had then ([`WarningTimeline::active_at`]), so a loop
//! shows warnings being issued, trimmed and cancelled at the right frames.
//!
//! Each event is identified across its messages by its VTEC
//! ([`WarningKey`]): office, phenomenon, significance and event number.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde_json::Value;

use crate::{geo::LatLon, overlay::RadarProjection, radar::graphic::Point};

/// A VTEC phenomenon code.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Phenomenon {
    /// `TO`: tornado.
    Tornado,
    /// `SV`: severe thunderstorm.
    SevereThunderstorm,
    /// `FF`: flash flood.
    FlashFlood,
    /// `EW`: extreme wind.
    ExtremeWind,
    /// `SQ`: snow squall.
    SnowSquall,
    /// `MA`: marine (with significance `W`, a special marine warning).
    Marine,
    /// Any other code, as written.
    Other(String),
}

impl Phenomenon {
    /// From a VTEC code (`TO`, `SV`…).
    pub fn from_code(code: &str) -> Self {
        match code {
            "TO" => Phenomenon::Tornado,
            "SV" => Phenomenon::SevereThunderstorm,
            "FF" => Phenomenon::FlashFlood,
            "EW" => Phenomenon::ExtremeWind,
            "SQ" => Phenomenon::SnowSquall,
            "MA" => Phenomenon::Marine,
            other => Phenomenon::Other(other.to_owned()),
        }
    }

    /// The VTEC code.
    pub fn code(&self) -> &str {
        match self {
            Phenomenon::Tornado => "TO",
            Phenomenon::SevereThunderstorm => "SV",
            Phenomenon::FlashFlood => "FF",
            Phenomenon::ExtremeWind => "EW",
            Phenomenon::SnowSquall => "SQ",
            Phenomenon::Marine => "MA",
            Phenomenon::Other(code) => code,
        }
    }

    /// The warning's name: `Tornado Warning`.
    pub fn event_name(&self) -> &str {
        match self {
            Phenomenon::Tornado => "Tornado Warning",
            Phenomenon::SevereThunderstorm => "Severe Thunderstorm Warning",
            Phenomenon::FlashFlood => "Flash Flood Warning",
            Phenomenon::ExtremeWind => "Extreme Wind Warning",
            Phenomenon::SnowSquall => "Snow Squall Warning",
            Phenomenon::Marine => "Special Marine Warning",
            Phenomenon::Other(code) => code,
        }
    }

    /// A short word for counts: `2 tornado · 3 severe`.
    pub fn short_name(&self) -> &str {
        match self {
            Phenomenon::Tornado => "tornado",
            Phenomenon::SevereThunderstorm => "severe",
            Phenomenon::FlashFlood => "flash flood",
            Phenomenon::ExtremeWind => "extreme wind",
            Phenomenon::SnowSquall => "snow squall",
            Phenomenon::Marine => "marine",
            Phenomenon::Other(code) => code,
        }
    }

    /// Draw order: higher draws on top (tornado last).
    pub fn severity(&self) -> u8 {
        match self {
            Phenomenon::Other(_) => 0,
            Phenomenon::Marine => 1,
            Phenomenon::FlashFlood => 2,
            Phenomenon::SnowSquall => 3,
            Phenomenon::SevereThunderstorm => 4,
            Phenomenon::ExtremeWind => 5,
            Phenomenon::Tornado => 6,
        }
    }

    /// Outline colour, straight-alpha RGBA.
    pub fn color(&self) -> [u8; 4] {
        match self {
            Phenomenon::Tornado => [0xFF, 0x20, 0x20, 0xFF],
            Phenomenon::SevereThunderstorm => [0xFF, 0xD7, 0x00, 0xFF],
            Phenomenon::FlashFlood => [0x20, 0xE0, 0x50, 0xFF],
            Phenomenon::ExtremeWind => [0xFF, 0x40, 0xFF, 0xFF],
            Phenomenon::SnowSquall => [0x60, 0xC0, 0xFF, 0xFF],
            Phenomenon::Marine => [0xFF, 0x90, 0x20, 0xFF],
            Phenomenon::Other(_) => [0xC0, 0xC0, 0xC0, 0xFF],
        }
    }
}

/// The warnings drawn: `(phenomenon, significance)`. Flood warnings and
/// advisories (`FL.W`, `FA.Y`) carry polygons too, but are left for a
/// "minor warnings" layer.
pub const IN_SCOPE: [(&str, &str); 6] = [("TO", "W"), ("SV", "W"), ("FF", "W"), ("EW", "W"), ("SQ", "W"), ("MA", "W")];

/// The NWS API's `event` names of [`IN_SCOPE`], for the `event=` filter.
pub const NWS_EVENTS: [&str; 6] = [
    "Tornado Warning",
    "Severe Thunderstorm Warning",
    "Flash Flood Warning",
    "Extreme Wind Warning",
    "Snow Squall Warning",
    "Special Marine Warning",
];

/// A VTEC action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VtecAction {
    New,
    Con,
    Ext,
    Exa,
    Exb,
    Cor,
    Can,
    Exp,
    Upg,
    /// `ROU` (routine) or anything else.
    Other,
}

impl VtecAction {
    pub fn from_code(code: &str) -> Self {
        match code {
            "NEW" => VtecAction::New,
            "CON" => VtecAction::Con,
            "EXT" => VtecAction::Ext,
            "EXA" => VtecAction::Exa,
            "EXB" => VtecAction::Exb,
            "COR" => VtecAction::Cor,
            "CAN" => VtecAction::Can,
            "EXP" => VtecAction::Exp,
            "UPG" => VtecAction::Upg,
            _ => VtecAction::Other,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            VtecAction::New => "NEW",
            VtecAction::Con => "CON",
            VtecAction::Ext => "EXT",
            VtecAction::Exa => "EXA",
            VtecAction::Exb => "EXB",
            VtecAction::Cor => "COR",
            VtecAction::Can => "CAN",
            VtecAction::Exp => "EXP",
            VtecAction::Upg => "UPG",
            VtecAction::Other => "ROU",
        }
    }

    /// The message ends the event: cancelled, expired, or upgraded to
    /// another warning.
    pub fn ends_event(self) -> bool {
        matches!(self, VtecAction::Can | VtecAction::Exp | VtecAction::Upg)
    }
}

/// One event's identity across its messages.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WarningKey {
    /// Issuing office, four letters: `KTAE`.
    pub office: String,
    pub phenomenon: Phenomenon,
    /// `W` (warning), `A` (watch), `Y` (advisory)…
    pub significance: String,
    /// Event tracking number, per office, phenomenon and year.
    pub etn: u16,
    /// The year of the event's end time (VTEC numbers restart each year).
    pub year: i32,
}

impl std::fmt::Display for WarningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}.{:04}.{}", self.office, self.phenomenon.code(), self.significance, self.etn, self.year)
    }
}

/// A parsed VTEC string: `/O.NEW.KTAE.TO.W.0056.261130T0023Z-261130T0100Z/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vtec {
    pub action: VtecAction,
    pub key: WarningKey,
    /// `None` for `000000T0000Z` (an update of an event already begun).
    pub begin: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
}

impl Vtec {
    /// Parses a P-VTEC string, with or without its slashes.
    pub fn parse(s: &str) -> Option<Vtec> {
        let fields: Vec<&str> = s.trim().trim_matches('/').split('.').collect();
        let [_class, action, office, phenomenon, significance, etn, times] = fields[..] else { return None };
        let (begin, end) = times.split_once('-')?;
        let begin = vtec_time(begin)?;
        let end = vtec_time(end)?;
        let year = end.or(begin)?.format("%Y").to_string().parse().ok()?;
        Some(Vtec {
            action: VtecAction::from_code(action),
            key: WarningKey {
                office: office.to_owned(),
                phenomenon: Phenomenon::from_code(phenomenon),
                significance: significance.to_owned(),
                etn: etn.parse().ok()?,
                year,
            },
            begin,
            end,
        })
    }
}

/// `261130T0023Z` → a time; `000000T0000Z` → `Some(None)`; junk → `None`.
fn vtec_time(s: &str) -> Option<Option<DateTime<Utc>>> {
    if s.starts_with("000000") {
        return Some(None);
    }
    NaiveDateTime::parse_from_str(s, "%y%m%dT%H%MZ").ok().map(|t| Some(t.and_utc()))
}

/// Storm motion from the message: `…storm…240DEG…32KT…30.12,-85.78`.
#[derive(Debug, Clone, PartialEq)]
pub struct StormMotion {
    pub time: DateTime<Utc>,
    /// The direction the storm moves *from*, degrees true.
    pub from_deg: u16,
    pub speed_kt: u16,
    /// The storm's position(s).
    pub points: Vec<LatLon>,
}

impl StormMotion {
    pub fn parse(s: &str) -> Option<StormMotion> {
        let parts: Vec<&str> = s.split("...").collect();
        let [time, _what, deg, kt, points @ ..] = &parts[..] else { return None };
        let points = points
            .join(" ")
            .split_whitespace()
            .filter_map(|p| {
                let (lat, lon) = p.split_once(',')?;
                Some(LatLon::new(lat.parse().ok()?, lon.parse().ok()?))
            })
            .collect();
        Some(StormMotion {
            time: DateTime::parse_from_rfc3339(time).ok()?.to_utc(),
            from_deg: deg.strip_suffix("DEG")?.parse().ok()?,
            speed_kt: kt.strip_suffix("KT")?.parse().ok()?,
            points,
        })
    }

    /// `moving NE at 37 mph` (the direction it moves toward).
    pub fn describe(&self) -> String {
        const POINTS: [&str; 16] =
            ["N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW"];
        let toward = (f64::from(self.from_deg) + 180.0).rem_euclid(360.0);
        let point = POINTS[((toward / 22.5).round() as usize) % 16];
        let mph = (f64::from(self.speed_kt) * 1.150_779).round();
        if self.speed_kt == 0 { "stationary".to_owned() } else { format!("moving {point} at {mph} mph") }
    }
}

/// The impact tags a warning may carry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WarningTags {
    /// `RADAR INDICATED`, `OBSERVED`, `POSSIBLE` (tornado or waterspout).
    pub tornado_detection: Option<String>,
    /// `CONSIDERABLE`, `CATASTROPHIC`.
    pub tornado_damage_threat: Option<String>,
    pub thunderstorm_damage_threat: Option<String>,
    pub flash_flood_damage_threat: Option<String>,
    /// Inches.
    pub max_hail_in: Option<f32>,
    /// As written: `60 MPH` (`70 KT` on marine warnings).
    pub max_wind_gust: Option<String>,
    /// A particularly dangerous situation.
    pub pds: bool,
    /// A tornado or flash flood emergency.
    pub emergency: bool,
}

impl WarningTags {
    /// `Tornado: observed · Hail: 1.00 in · Wind: 60 MPH · Damage: considerable`,
    /// the tags that are set.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let lower = |s: &String| s.to_lowercase();
        if self.emergency {
            lines.push("Emergency".to_owned());
        }
        if self.pds {
            lines.push("Particularly dangerous situation".to_owned());
        }
        if let Some(t) = &self.tornado_detection {
            lines.push(format!("Tornado: {}", lower(t)));
        }
        if let Some(h) = self.max_hail_in.filter(|h| *h > 0.0) {
            lines.push(format!("Hail: {h:.2} in"));
        }
        if let Some(w) = &self.max_wind_gust {
            lines.push(format!("Wind: {}", w.to_lowercase()));
        }
        for (what, threat) in [
            ("Tornado damage", &self.tornado_damage_threat),
            ("Damage", &self.thunderstorm_damage_threat),
            ("Flash flood damage", &self.flash_flood_damage_threat),
        ] {
            if let Some(t) = threat {
                lines.push(format!("{what}: {}", lower(t)));
            }
        }
        lines
    }
}

/// Where a message came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarningSource {
    /// `api.weather.gov`.
    Nws,
    /// The Iowa Environmental Mesonet.
    Iem,
}

/// One message's state of one warning polygon.
#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub key: WarningKey,
    pub phenomenon: Phenomenon,
    pub action: VtecAction,
    /// When this message was sent; it is in force from then until the next
    /// message for [`key`](Self::key).
    pub sent: DateTime<Utc>,
    /// When the event began (the VTEC begin time, or [`sent`](Self::sent)).
    pub issued: DateTime<Utc>,
    /// When the event ends.
    pub expires: DateTime<Utc>,
    /// The outer ring, closed.
    pub polygon: Vec<LatLon>,
    /// Issuing office: `KTAE`.
    pub office: String,
    /// The office's name when given: `NWS Tallahassee FL`.
    pub sender_name: Option<String>,
    /// `NWSheadline`, or the alert's headline.
    pub headline: Option<String>,
    pub description: String,
    pub instruction: Option<String>,
    pub motion: Option<StormMotion>,
    pub tags: WarningTags,
    /// The VTEC string as given.
    pub vtec: String,
    pub source: WarningSource,
}

impl Warning {
    /// Projects the ring around a radar.
    pub fn project(&self, projection: &RadarProjection) -> Vec<Point> {
        self.polygon
            .iter()
            .map(|p| {
                let (x_km, y_km) = projection.project(p.lon_deg, p.lat_deg);
                Point::new(x_km as f32, y_km as f32)
            })
            .collect()
    }

    /// A tornado emergency, a PDS or an observed tornado: drawn heavier,
    /// with a faint fill.
    pub fn is_emphasized(&self) -> bool {
        self.tags.emergency
            || self.tags.pds
            || self.tags.tornado_detection.as_deref() == Some("OBSERVED")
            || self.tags.tornado_damage_threat.as_deref() == Some("CATASTROPHIC")
    }

    /// How to draw it.
    pub fn style(&self) -> WarningStyle {
        let emphasized = self.is_emphasized();
        WarningStyle {
            color: self.phenomenon.color(),
            width_px: if emphasized { 3.5 } else { 2.5 },
            fill_alpha: if emphasized { 0.2 } else { 0.0 },
        }
    }

    /// Whether `at` lies inside the ring projected by `projection`.
    pub fn contains(&self, projection: &RadarProjection, at: Point) -> bool {
        ring_contains(&self.project(projection), at)
    }
}

/// How a warning polygon is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarningStyle {
    /// Outline colour, straight-alpha RGBA.
    pub color: [u8; 4],
    /// Outline width, pixels.
    pub width_px: f32,
    /// Fill opacity, 0 for none.
    pub fill_alpha: f32,
}

/// A dark outline drawn under a line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Casing {
    /// Straight-alpha RGBA.
    pub color: [u8; 4],
    /// Width on each side of the line, pixels.
    pub width_px: f32,
}

/// The casing drawn under every warning (as the interstates').
pub const WARNING_CASING: Casing = Casing { color: [0x10, 0x14, 0x18, 0x99], width_px: 1.0 };

/// Even–odd point-in-polygon test.
fn ring_contains(ring: &[Point], at: Point) -> bool {
    let (x, y) = (at.x_km, at.y_km);
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let (xi, yi) = (ring[i].x_km, ring[i].y_km);
        let (xj, yj) = (ring[(i + n - 1) % n].x_km, ring[(i + n - 1) % n].y_km);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
    }
    inside
}

/// Why a feed could not be read.
#[derive(Debug, thiserror::Error)]
pub enum WarningError {
    #[error("warning feed is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("warning feed is not a GeoJSON FeatureCollection")]
    NotFeatureCollection,
}

fn collection(json: &str) -> Result<(Value, Vec<Value>), WarningError> {
    let mut root: Value = serde_json::from_str(json)?;
    let features = match root.get_mut("features").map(Value::take) {
        Some(Value::Array(features)) => features,
        _ => return Err(WarningError::NotFeatureCollection),
    };
    Ok((root, features))
}

/// The outer rings of a GeoJSON `Polygon` or `MultiPolygon` (whose
/// positions are `[lon, lat]`).
fn rings(geometry: &Value) -> Vec<Vec<LatLon>> {
    let ring = |r: &Value| -> Option<Vec<LatLon>> {
        let points: Vec<LatLon> = r
            .as_array()?
            .iter()
            .filter_map(|p| Some(LatLon::new(p.get(1)?.as_f64()?, p.get(0)?.as_f64()?)))
            .collect();
        (points.len() >= 3).then_some(points)
    };
    let coordinates = &geometry["coordinates"];
    match geometry["type"].as_str() {
        Some("Polygon") => coordinates.get(0).and_then(ring).into_iter().collect(),
        Some("MultiPolygon") => coordinates
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|polygon| polygon.get(0).and_then(ring))
            .collect(),
        _ => Vec::new(),
    }
}

fn time(v: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.as_str()?).ok().map(|t| t.to_utc())
}

fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The first value of an NWS `parameters` entry (each is an array).
fn parameter(properties: &Value, name: &str) -> Option<String> {
    string(properties["parameters"][name].get(0)?)
}

fn in_scope(key: &WarningKey) -> bool {
    IN_SCOPE.iter().any(|&(p, s)| key.phenomenon.code() == p && key.significance == s)
}

/// Reads an NWS API alerts response (`/alerts` or `/alerts/active`):
/// every in-scope warning message with a polygon, and the next page's URL.
///
/// Features without a geometry (zone- and county-based products) and other
/// events are skipped. A `MultiPolygon` gives one [`Warning`] per ring. A
/// message listing several VTEC strings for one event (a partial cancel:
/// `CAN` for counties dropped, `CON` for the rest) keeps the continuing one.
pub fn parse_nws_alerts(json: &str) -> Result<(Vec<Warning>, Option<String>), WarningError> {
    let (root, features) = collection(json)?;
    let next = string(&root["pagination"]["next"]);
    let mut warnings = Vec::new();
    for feature in &features {
        let geometry = &feature["geometry"];
        if geometry.is_null() {
            continue;
        }
        let p = &feature["properties"];
        let Some(sent) = time(&p["sent"]) else { continue };
        let mut events: Vec<(Vtec, String)> = Vec::new();
        for v in p["parameters"]["VTEC"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let Some(vtec) = Vtec::parse(v).filter(|v| in_scope(&v.key)) else { continue };
            match events.iter_mut().find(|(e, _)| e.key == vtec.key) {
                Some(existing) if existing.0.action.ends_event() && !vtec.action.ends_event() => {
                    *existing = (vtec, v.to_owned())
                }
                Some(_) => {}
                None => events.push((vtec, v.to_owned())),
            }
        }
        if events.is_empty() {
            continue;
        }
        let rings = rings(geometry);
        let description = string(&p["description"]).unwrap_or_default();
        let upper = description.to_uppercase();
        let tags = WarningTags {
            tornado_detection: parameter(p, "tornadoDetection").or_else(|| parameter(p, "waterspoutDetection")),
            tornado_damage_threat: parameter(p, "tornadoDamageThreat"),
            thunderstorm_damage_threat: parameter(p, "thunderstormDamageThreat"),
            flash_flood_damage_threat: parameter(p, "flashFloodDamageThreat"),
            max_hail_in: parameter(p, "maxHailSize").and_then(|h| h.parse().ok()),
            max_wind_gust: parameter(p, "maxWindGust"),
            pds: upper.contains("PARTICULARLY DANGEROUS SITUATION"),
            emergency: upper.contains("TORNADO EMERGENCY") || upper.contains("FLASH FLOOD EMERGENCY"),
        };
        let fallback_end = time(&p["ends"]).or_else(|| time(&p["expires"]));
        for (vtec, vtec_string) in events {
            let Some(expires) = vtec.end.or(fallback_end) else { continue };
            for polygon in &rings {
                warnings.push(Warning {
                    key: vtec.key.clone(),
                    phenomenon: vtec.key.phenomenon.clone(),
                    action: vtec.action,
                    sent,
                    issued: vtec.begin.unwrap_or(sent),
                    expires,
                    polygon: polygon.clone(),
                    office: vtec.key.office.clone(),
                    sender_name: string(&p["senderName"]),
                    headline: parameter(p, "NWSheadline").or_else(|| string(&p["headline"])),
                    description: description.clone(),
                    instruction: string(&p["instruction"]),
                    motion: parameter(p, "eventMotionDescription").and_then(|m| StormMotion::parse(&m)),
                    tags: tags.clone(),
                    vtec: vtec_string.clone(),
                    source: WarningSource::Nws,
                });
            }
        }
    }
    Ok((warnings, next))
}

/// Reads an IEM `sbw.geojson` snapshot: the in-scope polygons in effect at
/// its `ts`. Each is one message, sent when its polygon began.
pub fn parse_iem_sbw(json: &str) -> Result<Vec<Warning>, WarningError> {
    let (_, features) = collection(json)?;
    let mut warnings = Vec::new();
    for feature in &features {
        let p = &feature["properties"];
        let (Some(phenomena), Some(significance), Some(wfo)) =
            (string(&p["phenomena"]), string(&p["significance"]), string(&p["wfo"]))
        else {
            continue;
        };
        let (Some(sent), Some(expires)) =
            (time(&p["polygon_begin"]), time(&p["expire_utc"]).or_else(|| time(&p["expire"])))
        else {
            continue;
        };
        let Some(etn) = p["eventid"].as_u64().and_then(|e| u16::try_from(e).ok()) else { continue };
        let office = if wfo.len() == 3 { format!("K{wfo}") } else { wfo };
        let key = WarningKey {
            office: office.clone(),
            phenomenon: Phenomenon::from_code(&phenomena),
            significance,
            etn,
            year: expires.format("%Y").to_string().parse().unwrap_or(0),
        };
        if !in_scope(&key) {
            continue;
        }
        let action = VtecAction::from_code(p["status"].as_str().unwrap_or(""));
        let tag = |name: &str| string(&p[name]).map(|s| s.to_uppercase());
        let tags = WarningTags {
            tornado_detection: tag("tornadotag").or_else(|| tag("waterspouttag")),
            tornado_damage_threat: if key.phenomenon == Phenomenon::Tornado { tag("damagetag") } else { None },
            thunderstorm_damage_threat: if key.phenomenon == Phenomenon::Tornado { None } else { tag("damagetag") },
            flash_flood_damage_threat: tag("floodtag_damage"),
            max_hail_in: p["hailtag"].as_f64().map(|h| h as f32),
            max_wind_gust: p["windtag"].as_f64().filter(|w| *w > 0.0).map(|w| format!("{w:.0} MPH")),
            pds: p["is_pds"].as_bool().unwrap_or(false),
            emergency: p["is_emergency"].as_bool().unwrap_or(false),
        };
        let issued = time(&p["issue"]).unwrap_or(sent);
        let begin = issued.format("%y%m%dT%H%MZ");
        let end = expires.format("%y%m%dT%H%MZ");
        let vtec = format!("/O.{}.{}.{}.{}.{:04}.{begin}-{end}/", action.code(), office, phenomena, key.significance, etn);
        for polygon in rings(&feature["geometry"]) {
            warnings.push(Warning {
                key: key.clone(),
                phenomenon: key.phenomenon.clone(),
                action,
                sent,
                issued,
                expires,
                polygon,
                office: office.clone(),
                sender_name: None,
                headline: string(&p["ps"]).map(|ps| format!("{ps} {etn} from {office}")),
                description: String::new(),
                instruction: None,
                motion: None,
                tags: tags.clone(),
                vtec: vtec.clone(),
                source: WarningSource::Iem,
            });
        }
    }
    Ok(warnings)
}

/// Warning messages, replayed by time.
#[derive(Debug, Clone, Default)]
pub struct WarningTimeline {
    /// Sorted by key, then sent time.
    messages: Vec<Warning>,
}

impl WarningTimeline {
    pub fn from_messages(messages: Vec<Warning>) -> Self {
        let mut timeline = WarningTimeline::default();
        timeline.extend(messages);
        timeline
    }

    /// Adds messages; ones already held (the same event, time and polygon,
    /// from a repeated page, poll or the other feed) are skipped. Returns
    /// how many were new.
    pub fn extend(&mut self, messages: impl IntoIterator<Item = Warning>) -> usize {
        let mut added = 0;
        for m in messages {
            let held = self
                .messages
                .iter()
                .any(|h| h.key == m.key && h.sent == m.sent && h.action == m.action && h.polygon == m.polygon);
            if !held {
                self.messages.push(m);
                added += 1;
            }
        }
        if added > 0 {
            self.messages.sort_by(|a, b| a.key.cmp(&b.key).then(a.sent.cmp(&b.sent)));
        }
        added
    }

    /// Every message held.
    pub fn messages(&self) -> &[Warning] {
        &self.messages
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Drops every event that ended before `t`: its newest message ended it,
    /// or expired, before then.
    pub fn prune_before(&mut self, t: DateTime<Utc>) {
        let mut ended = Vec::new();
        for group in self.messages.chunk_by(|a, b| a.key == b.key) {
            let last = group.last().expect("chunks are non-empty");
            let continuing = latest(group, last.sent);
            if continuing.iter().all(|m| m.expires < t) && (!continuing.is_empty() || last.sent < t) {
                ended.push(last.key.clone());
            }
        }
        self.messages.retain(|m| !ended.contains(&m.key));
    }

    /// The warnings in effect at `t`: for each event, the polygon(s) of its
    /// newest messages sent at or before `t`, unless they cancelled, expired
    /// or upgraded it, or `t` is past its expiry. Least severe first, so
    /// drawing in order puts tornadoes on top.
    ///
    /// A partial cancel comes as two messages sent together, `CAN` for the
    /// area dropped and `CON` for the rest: the event continues.
    pub fn active_at(&self, t: DateTime<Utc>) -> Vec<&Warning> {
        let mut active = Vec::new();
        for group in self.messages.chunk_by(|a, b| a.key == b.key) {
            let Some(newest) = group.iter().rev().find(|m| m.sent <= t) else { continue };
            active.extend(latest(group, newest.sent).into_iter().filter(|m| t < m.expires));
        }
        active.sort_by_key(|w| w.phenomenon.severity());
        active
    }
}

/// The messages of one event sent at `sent` that keep it going (not a
/// cancel, expiry or upgrade).
fn latest(group: &[Warning], sent: DateTime<Utc>) -> Vec<&Warning> {
    group.iter().filter(|m| m.sent == sent && !m.action.ends_event()).collect()
}

/// The NWS history URL for in-scope warnings sent between `start` and `end`.
pub fn nws_history_url(start: DateTime<Utc>, end: DateTime<Utc>) -> String {
    format!(
        "https://api.weather.gov/alerts?start={}&end={}&event={}",
        start.format("%Y-%m-%dT%H:%M:%SZ"),
        end.format("%Y-%m-%dT%H:%M:%SZ"),
        nws_event_list()
    )
}

/// The NWS URL for the in-scope warnings in effect now.
pub fn nws_active_url() -> String {
    format!("https://api.weather.gov/alerts/active?status=actual&event={}", nws_event_list())
}

/// The IEM URL for the polygons in effect at `t`.
pub fn iem_sbw_url(t: DateTime<Utc>) -> String {
    format!("https://mesonet.agron.iastate.edu/geojson/sbw.geojson?ts={}", t.format("%Y-%m-%dT%H:%MZ"))
}

fn nws_event_list() -> String {
    NWS_EVENTS.join(",").replace(' ', "%20")
}
