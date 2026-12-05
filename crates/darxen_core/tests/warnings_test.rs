//! NWS storm-based warnings: parsing the NWS API and IEM feeds, and
//! replaying messages by time.
//!
//! Fixtures (`tests/fixtures/warnings/`):
//! * `nws_tor_ktae_20261130.json`: the Panama City tornado warning
//!   KTAE TO.W.0056 (NEW 00:23Z, CON 00:37Z, CAN 00:45Z on 2026-11-30),
//!   from `/alerts?start=…&event=Tornado Warning`;
//! * `nws_history_page1.json` / `page2.json`: the same window for tornado
//!   and severe warnings at `limit=3`, page 1 with its `next` link (page 2's
//!   own link was removed, making it the last);
//! * `iem_sbw_20261130T0030Z.json`: IEM's polygons in effect at 00:30Z;
//! * `nws_svr_ktbw_sequence.json`: hand-made, KTBW SV.W.0101 NEW → CON
//!   (smaller) → EXP, SV.W.0102 alongside it, and a feature with no polygon;
//! * `nws_marine_kilm_partial_cancel.json`: KILM MA.W.0100, whose 08:07Z
//!   update came as a CAN and a CON sent together.

use chrono::{DateTime, Utc};
use darxen_core::{
    geo::LatLon,
    overlay::{MapExtent, RadarProjection},
    radar::graphic::Point,
    sites,
    warnings::{
        Phenomenon, StormMotion, VtecAction, Vtec, WarningKey, WarningSource, WarningTimeline, iem_sbw_url,
        nws_active_url, nws_history_url, parse_iem_sbw, parse_nws_alerts,
    },
};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/warnings/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().to_utc()
}

fn tor_key() -> WarningKey {
    WarningKey {
        office: "KTAE".into(),
        phenomenon: Phenomenon::Tornado,
        significance: "W".into(),
        etn: 56,
        year: 2026,
    }
}

#[test]
fn vtec_strings_parse() {
    let v = Vtec::parse("/O.NEW.KTAE.TO.W.0056.261130T0023Z-261130T0100Z/").unwrap();
    assert_eq!(v.action, VtecAction::New);
    assert_eq!(v.key, tor_key());
    assert_eq!(v.begin, Some(t("2026-11-30T00:23:00Z")));
    assert_eq!(v.end, Some(t("2026-11-30T01:00:00Z")));
    let con = Vtec::parse("/O.CON.KTAE.TO.W.0056.000000T0000Z-261130T0100Z/").unwrap();
    assert_eq!((con.action, con.begin, con.key), (VtecAction::Con, None, tor_key()));
    assert!(Vtec::parse("/O.NEW.KTAE/").is_none());
    assert_eq!(tor_key().to_string(), "KTAE.TO.W.0056.2026");
}

#[test]
fn nws_messages_carry_key_action_times_and_polygon() {
    let (warnings, next) = parse_nws_alerts(&fixture("nws_tor_ktae_20261130.json")).unwrap();
    assert_eq!(next, None);
    let actions: Vec<_> = warnings.iter().map(|w| (w.action, w.sent)).collect();
    assert_eq!(
        actions,
        [
            (VtecAction::Can, t("2026-11-30T00:45:00Z")),
            (VtecAction::Con, t("2026-11-30T00:37:00Z")),
            (VtecAction::New, t("2026-11-30T00:23:00Z")),
        ]
    );
    let new = &warnings[2];
    assert!(warnings.iter().all(|w| w.key == tor_key() && w.source == WarningSource::Nws));
    assert_eq!(new.phenomenon, Phenomenon::Tornado);
    assert_eq!((new.issued, new.expires), (t("2026-11-30T00:23:00Z"), t("2026-11-30T01:00:00Z")));
    assert_eq!(warnings[1].issued, warnings[1].sent, "an update's VTEC has no begin time");
    assert_eq!(new.polygon.len(), 9);
    assert_eq!(new.polygon[0], LatLon::new(30.37, -85.61));
    assert_eq!(new.polygon.first(), new.polygon.last(), "closed");
    assert_eq!(new.office, "KTAE");
    assert_eq!(new.sender_name.as_deref(), Some("NWS Tallahassee FL"));
    assert!(new.headline.as_deref().unwrap().starts_with("Tornado Warning issued November 29"));
    assert!(new.description.contains("Panama City"));
    assert_eq!(new.tags.tornado_detection.as_deref(), Some("RADAR INDICATED"));
    assert_eq!(new.tags.max_hail_in, Some(0.0));
    assert!(!new.is_emphasized());
    assert_eq!(new.style().color, [0xFF, 0x20, 0x20, 0xFF]);
    assert_eq!((new.style().width_px, new.style().fill_alpha), (2.5, 0.0));
    let motion = new.motion.as_ref().unwrap();
    assert_eq!((motion.from_deg, motion.speed_kt, motion.points.clone()), (240, 32, vec![LatLon::new(30.12, -85.78)]));
    assert_eq!(motion.describe(), "moving ENE at 37 mph", "from 240°: toward 60°");
}

#[test]
fn features_without_a_polygon_are_skipped() {
    let (warnings, _) = parse_nws_alerts(&fixture("nws_svr_ktbw_sequence.json")).unwrap();
    assert_eq!(warnings.len(), 4, "the polygon-less 0100 is left out");
    assert!(warnings.iter().all(|w| w.key.etn != 100));
    let sv = &warnings[0];
    assert_eq!(sv.tags.max_wind_gust.as_deref(), Some("60 MPH"));
    assert_eq!(sv.tags.thunderstorm_damage_threat.as_deref(), Some("CONSIDERABLE"));
    assert_eq!(sv.tags.lines(), ["Hail: 1.00 in", "Wind: 60 mph", "Damage: considerable"]);
}

#[test]
fn the_timeline_replays_issue_update_and_expiry() {
    let (messages, _) = parse_nws_alerts(&fixture("nws_svr_ktbw_sequence.json")).unwrap();
    let timeline = WarningTimeline::from_messages(messages);
    type Ring = Vec<LatLon>;
    let polygons = |at: &str| -> Vec<(u16, usize, Ring)> {
        timeline.active_at(t(at)).iter().map(|w| (w.key.etn, w.polygon.len(), w.polygon.clone())).collect()
    };
    // GeoJSON order, [lon, lat].
    let ring = |points: &[(f64, f64)]| -> Ring { points.iter().map(|&(lon, lat)| LatLon::new(lat, lon)).collect() };
    let big = ring(&[(-82.5, 27.8), (-82.0, 27.8), (-82.0, 28.1), (-82.5, 28.1), (-82.5, 27.8)]);
    let small = ring(&[(-82.3, 27.85), (-82.0, 27.85), (-82.0, 28.05), (-82.3, 28.05), (-82.3, 27.85)]);
    assert!(polygons("2026-11-30T22:59:00Z").is_empty(), "before the issue");
    assert_eq!(polygons("2026-11-30T23:00:00Z"), [(101, 5, big.clone())], "issued at 23:00");
    let both = polygons("2026-11-30T23:15:00Z");
    assert_eq!(both.len(), 2, "two warnings with different ETNs are both active");
    assert_eq!(both[0].2, big);
    assert_eq!(polygons("2026-11-30T23:20:00Z")[0].2, small, "the update trims the polygon");
    let after = polygons("2026-11-30T23:45:00Z");
    assert_eq!(after.iter().map(|p| p.0).collect::<Vec<_>>(), [102], "0101 expired; 0102 runs to 00:00");
    assert!(polygons("2026-12-01T00:00:00Z").is_empty(), "0102 past its expiry");
}

#[test]
fn a_cancel_hides_the_warning_from_its_time() {
    let (messages, _) = parse_nws_alerts(&fixture("nws_tor_ktae_20261130.json")).unwrap();
    let timeline = WarningTimeline::from_messages(messages);
    let at = |s: &str| timeline.active_at(t(s)).iter().map(|w| w.action).collect::<Vec<_>>();
    assert_eq!(at("2026-11-30T00:22:59Z"), []);
    assert_eq!(at("2026-11-30T00:23:00Z"), [VtecAction::New]);
    assert_eq!(at("2026-11-30T00:44:59Z"), [VtecAction::Con]);
    assert_eq!(at("2026-11-30T00:45:00Z"), [], "cancelled at 00:45, before its 01:00 expiry");
}

#[test]
fn a_partial_cancel_keeps_the_rest_of_the_warning() {
    // KILM MA.W.0100: NEW 07:55Z; at 08:07Z a CAN (zones dropped) and a CON
    // (the rest) sent together; the final CAN at 08:20Z.
    let (messages, _) = parse_nws_alerts(&fixture("nws_marine_kilm_partial_cancel.json")).unwrap();
    assert_eq!(messages.len(), 4);
    let mut timeline = WarningTimeline::from_messages(messages);
    let at = |timeline: &WarningTimeline, s: &str| timeline.active_at(t(s)).iter().map(|w| w.action).collect::<Vec<_>>();
    assert_eq!(at(&timeline, "2026-11-30T08:00:00Z"), [VtecAction::New]);
    assert_eq!(at(&timeline, "2026-11-30T08:10:00Z"), [VtecAction::Con], "the CON half continues");
    assert_eq!(at(&timeline, "2026-11-30T08:20:00Z"), []);
    timeline.prune_before(t("2026-11-30T08:15:00Z"));
    assert_eq!(timeline.len(), 4, "not ended at 08:15");
    timeline.prune_before(t("2026-11-30T08:21:00Z"));
    assert!(timeline.is_empty());
}

#[test]
fn repeated_messages_are_held_once_and_ended_events_pruned() {
    let (messages, _) = parse_nws_alerts(&fixture("nws_tor_ktae_20261130.json")).unwrap();
    let mut timeline = WarningTimeline::from_messages(messages.clone());
    assert_eq!(timeline.extend(messages), 0, "a repeated page adds nothing");
    let iem = parse_iem_sbw(&fixture("iem_sbw_20261130T0030Z.json")).unwrap();
    let before = timeline.len();
    timeline.extend(iem.into_iter().filter(|w| w.key == tor_key()));
    assert_eq!(timeline.len(), before, "IEM's copy of the NEW polygon is the NWS message");
    timeline.prune_before(t("2026-11-30T00:44:00Z"));
    assert_eq!(timeline.len(), 3, "still running at 00:44");
    timeline.prune_before(t("2026-11-30T00:46:00Z"));
    assert!(timeline.is_empty(), "cancelled at 00:45");
}

#[test]
fn pagination_gives_the_next_url() {
    let (page1, next) = parse_nws_alerts(&fixture("nws_history_page1.json")).unwrap();
    let next = next.expect("page 1 links to page 2");
    assert!(next.starts_with("https://api.weather.gov/alerts?") && next.contains("cursor="), "{next}");
    let (page2, last) = parse_nws_alerts(&fixture("nws_history_page2.json")).unwrap();
    assert_eq!(last, None);
    assert_eq!(page1.len(), 3);
    let keys: Vec<_> = page2.iter().map(|w| w.key.to_string()).collect();
    assert_eq!(keys, ["KTAE.TO.W.0055.2026", "KTAE.TO.W.0055.2026", "KLMK.SV.W.0252.2026"]);
    assert_eq!(page2[2].action, VtecAction::Exp);
}

#[test]
fn iem_and_nws_agree_on_the_same_event() {
    let iem = parse_iem_sbw(&fixture("iem_sbw_20261130T0030Z.json")).unwrap();
    let phenomena: Vec<_> = iem.iter().map(|w| w.phenomenon.code()).collect();
    assert_eq!(phenomena, ["MA", "TO"], "flood warnings are out of scope");
    let tor = iem.iter().find(|w| w.key == tor_key()).unwrap();
    let (nws, _) = parse_nws_alerts(&fixture("nws_tor_ktae_20261130.json")).unwrap();
    let new = nws.iter().find(|w| w.action == VtecAction::New).unwrap();
    assert_eq!(tor.polygon, new.polygon);
    assert_eq!((tor.action, tor.sent, tor.source), (VtecAction::New, new.sent, WarningSource::Iem));
    assert_eq!(tor.expires, t("2026-11-30T00:45:00Z"), "IEM ends it at the cancel");
    assert_eq!(tor.tags.tornado_detection.as_deref(), Some("RADAR INDICATED"));
    let marine = &iem[0];
    assert_eq!(marine.key.to_string(), "KTAE.MA.W.0475.2026");
    assert_eq!(marine.tags.max_wind_gust.as_deref(), Some("34 MPH"));
    assert_eq!(WarningTimeline::from_messages(iem.clone()).active_at(t("2026-11-30T00:30:00Z")).len(), 2);
}

#[test]
fn the_panama_city_polygon_projects_around_kevx() {
    let kevx = sites::by_icao("KEVX").unwrap();
    let projection = RadarProjection::new(kevx.lat_deg, kevx.lon_deg, MapExtent::Range(500.0)).unwrap();
    let (nws, _) = parse_nws_alerts(&fixture("nws_tor_ktae_20261130.json")).unwrap();
    let new = nws.iter().find(|w| w.action == VtecAction::New).unwrap();
    let ring = new.project(&projection);
    assert_eq!(ring.len(), new.polygon.len());
    for (&p, &Point { x_km: x, y_km: y }) in new.polygon.iter().zip(&ring) {
        let (lat, lon) = (p.lat_deg, p.lon_deg);
        // Range and bearing on the sphere, independently of the projection.
        let range = kevx.location().distance_km(p);
        let (p1, p2) = (kevx.lat_deg.to_radians(), lat.to_radians());
        let dl = (lon - kevx.lon_deg).to_radians();
        let bearing = (dl.sin() * p2.cos()).atan2(p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos());
        let (ex, ey) = (range * bearing.sin(), range * bearing.cos());
        assert!((f64::from(x) - ex).hypot(f64::from(y) - ey) < 1.0, "({lon}, {lat}): ({x}, {y}) vs ({ex}, {ey})");
    }
    // Panama City is south-east of KEVX (Red Bay, inland of Fort Walton Beach).
    let (cx, cy) = ring.iter().fold((0.0, 0.0), |(sx, sy), p| (sx + p.x_km, sy + p.y_km));
    let (cx, cy) = (cx / ring.len() as f32, cy / ring.len() as f32);
    assert!(cx > 10.0 && cx < 60.0 && cy < -20.0 && cy > -70.0, "({cx}, {cy})");
    assert!(new.contains(&projection, Point::new(cx, cy)));
    assert!(!new.contains(&projection, Point::new(cx + 100.0, cy)));
}

#[test]
fn motion_and_urls() {
    let m = StormMotion::parse("2026-11-30T23:00:00-00:00...storm...270DEG...22KT...27.94,-82.29 27.90,-82.40").unwrap();
    assert_eq!(m.points.len(), 2);
    assert_eq!(m.describe(), "moving E at 25 mph");
    let url = nws_history_url(t("2026-11-30T22:00:00Z"), t("2026-11-30T23:00:00Z"));
    assert!(url.starts_with("https://api.weather.gov/alerts?start=2026-11-30T22:00:00Z&end=2026-11-30T23:00:00Z&event=Tornado%20Warning,"), "{url}");
    assert!(nws_active_url().contains("/alerts/active?status=actual&event=Tornado%20Warning,Severe%20Thunderstorm%20Warning"));
    assert_eq!(iem_sbw_url(t("2026-11-30T00:30:00Z")), "https://mesonet.agron.iastate.edu/geojson/sbw.geojson?ts=2026-11-30T00:30Z");
}
