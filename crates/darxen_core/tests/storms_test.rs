//! The storm-cell products (58 STI, 59 HI, 141 MD, 61 TVS) and the scene
//! joined from them.
//!
//! Fixtures: KTLX (Oklahoma City), the 2013-05-20 20:20:58Z volume, during
//! the Moore tornado (`tests/fixtures/storms/ktlx-*.l3`); a KTLX TVS
//! product with no detections from earlier that day (`-none`); and a KDMX
//! MD product from 2024-05-21 with the newer `9L` strength ranks.

use darxen_core::{
    radar::{self, graphic::GraphicPacket, symbology, Level3Product},
    storms::{MesoKind, Movement, Point, StormId, StormProduct, StormScene},
};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/storms/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn load(name: &str) -> Level3Product {
    radar::parse(&fixture(name)).unwrap()
}

fn moore() -> StormScene {
    StormScene::from_products(
        Some(&load("ktlx-58sti.l3")),
        Some(&load("ktlx-59hi.l3")),
        Some(&load("ktlx-141md.l3")),
        Some(&load("ktlx-61tvs.l3")),
    )
}

fn id(s: &str) -> StormId {
    StormId::parse(s).unwrap()
}

#[test]
fn sti_cells_and_tracks() {
    let sti = load("ktlx-58sti.l3");
    assert_eq!(sti.description.product_code, 58);
    let symbology = sti.symbology.as_ref().unwrap();
    assert!(symbology.skipped_packets.is_empty());
    let scene = StormScene::from_products(Some(&sti), None, None, None);
    assert_eq!(scene.volume().unwrap().to_rfc3339(), "2013-05-20T20:20:58+00:00");
    assert_eq!(scene.cells().len(), 24);

    let y1 = scene.cell(id("Y1")).unwrap();
    assert_eq!(y1.past.len(), 3);
    assert_eq!(y1.forecast.len(), 4);
    assert_eq!(y1.movement, Some(Movement { from_deg: 249.0, speed_kt: 21.0 }));
    // The forecast runs away from the current position, 15 minutes apart.
    let step = |a: Point, b: Point| a.distance_km(b);
    assert!(step(y1.at, y1.forecast[0]) > 5.0);
    assert!(step(y1.forecast[0], y1.forecast[3]) > step(y1.at, y1.forecast[0]));

    // A new cell: no tracks, no movement.
    let j2 = scene.cell(id("J2")).unwrap();
    assert!(j2.past.is_empty() && j2.forecast.is_empty());
    assert_eq!(j2.movement, None);
}

/// I is east and J north (unlike the raster products' rows): every cell's
/// bearing and range match its row in the STI table.
#[test]
fn cell_positions_match_the_table() {
    let sti = load("ktlx-58sti.l3");
    let scene = StormScene::from_products(Some(&sti), None, None, None);
    let rows: Vec<String> = sti.tabular.as_ref().unwrap().lines().map(str::to_owned).collect();
    for cell in scene.cells() {
        let name = cell.id.to_string();
        let row = rows
            .iter()
            .find(|l| l.split_whitespace().next() == Some(name.as_str()) && l.contains('/'))
            .unwrap_or_else(|| panic!("{name}: no row"));
        let az_ran = row.replace("/ ", "/").replace("/ ", "/");
        let (az, ran) = az_ran.split_whitespace().nth(1).unwrap().split_once('/').unwrap();
        let (az, ran): (f32, f32) = (az.parse().unwrap(), ran.parse().unwrap());
        let got = cell.at.az_ran();
        let (got_az, got_ran) = (got.az_deg, got.range_nmi);
        let d_az = (got_az - az + 540.0).rem_euclid(360.0) - 180.0;
        assert!(d_az.abs() <= 1.0, "{name}: {got_az:.1}° where the table has {az}°");
        assert!((got_ran - ran).abs() <= 1.0, "{name}: {got_ran:.1} nmi where the table has {ran}");
    }
}

#[test]
fn hail() {
    let hi = load("ktlx-59hi.l3");
    let hail: Vec<_> = hi
        .symbology
        .as_ref()
        .unwrap()
        .graphics
        .iter()
        .filter(|p| matches!(p, GraphicPacket::Hail { .. }))
        .collect();
    assert_eq!(hail.len(), 24);

    let scene = moore();
    let y1 = scene.cell(id("Y1")).unwrap().hail.unwrap();
    assert_eq!((y1.poh, y1.posh, y1.max_size_in), (Some(100), Some(100), Some(3)));
    let g1 = scene.cell(id("G1")).unwrap().hail.unwrap();
    assert_eq!((g1.poh, g1.posh), (Some(100), Some(80)));
    // Beyond the algorithm's range (−999): unknown, as the table says.
    let e1 = scene.cell(id("E1")).unwrap().hail.unwrap();
    assert_eq!((e1.poh, e1.posh), (None, None));
    assert!(scene.cells().iter().all(|c| c.hail.is_some()));
}

#[test]
fn mesocyclones() {
    let scene = moore();
    let mesos: Vec<_> = scene.mesos().collect();
    assert_eq!(mesos.len(), 4);
    assert!(scene.orphan_mesos().is_empty());

    let y1 = scene.cell(id("Y1")).unwrap();
    let ids: Vec<_> = y1.mesos.iter().map(|m| m.circ_id).collect();
    assert_eq!(ids, [Some(992), Some(61)]);
    let m992 = &y1.mesos[0];
    assert_eq!((m992.kind, m992.rank, m992.radius_km), (MesoKind::LowBased, Some(10), 3.75));
    assert!(m992.strong());
    assert_eq!(m992.past.len(), 9);
    assert_eq!(m992.forecast.len(), 6);

    // Circulation 10: rank 7, elevated, in M0 (the Moore storm).
    let m0 = scene.cell(id("M0")).unwrap();
    assert_eq!(m0.mesos.len(), 1);
    assert_eq!((m0.mesos[0].circ_id, m0.mesos[0].kind, m0.mesos[0].rank), (Some(10), MesoKind::Elevated, Some(7)));
    assert!(!m0.mesos[0].strong());
}

#[test]
fn newer_md_ranks_with_low_level_marks() {
    let md = load("kdmx-141md-2024.l3");
    let scene = StormScene::from_products(None, None, Some(&md), None);
    // No STI: every circulation is an orphan, still with the table's rank
    // and storm.
    let m884 = scene.orphan_mesos().iter().find(|m| m.circ_id == Some(884)).unwrap();
    assert_eq!(m884.rank, Some(9));
    assert_eq!(m884.storm_id, Some(id("V2")));
    let m547 = scene.orphan_mesos().iter().find(|m| m.circ_id == Some(547)).unwrap();
    assert_eq!((m547.rank, m547.storm_id), (Some(5), Some(id("S6"))));
}

#[test]
fn tvs() {
    let scene = moore();
    assert!(scene.orphan_tvs().is_empty());
    assert_eq!(scene.cell(id("M0")).unwrap().tvs.len(), 2);
    assert_eq!(scene.cell(id("D0")).unwrap().tvs.len(), 1);
    assert!(scene.tvs().all(|t| !t.elevated));
}

/// A TVS product without detections has no symbology block at all.
#[test]
fn no_tvs_is_no_symbology_block() {
    let tvs = load("ktlx-61tvs-none.l3");
    assert!(tvs.symbology.is_none());
    assert!(tvs.tabular.is_some());
    let scene = StormScene::from_products(None, None, None, Some(&tvs));
    assert!(scene.orphan_tvs().is_empty());
}

#[test]
fn table_rows_for_a_storm() {
    let scene = moore();
    let rows = scene.rows_for(id("M0"));
    let products: Vec<_> = rows.iter().map(|r| r.product).collect();
    assert_eq!(products, [StormProduct::Sti, StormProduct::Hail, StormProduct::Meso, StormProduct::Tvs]);
    let sti = &rows[0];
    assert_eq!(sti.rows, ["  M0     307/  9   219/ 13     328/  9   NO DATA   NO DATA   NO DATA    1.9/ 1.4"]);
    assert_eq!(sti.header.len(), 3);
    assert!(sti.header[1].contains("AZRAN"));
    assert!(rows[2].rows[0].starts_with("  10  270/ 10  7  M0"));
    assert_eq!(rows[3].rows.len(), 2);
    assert!(scene.rows_for(id("Z9")).is_empty());
}

#[test]
fn graphic_alphanumeric_pages() {
    let sti = load("ktlx-58sti.l3");
    let pages = &sti.graphic.as_ref().unwrap().pages;
    assert!(!pages.is_empty());
    assert!(pages[0].iter().any(|p| matches!(p, GraphicPacket::Text { .. })));
    assert_eq!(sti.tabular.as_ref().unwrap().pages.len(), 4);
}

/// A layer at HW60 of an otherwise empty message.
fn layer(packets: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 120];
    m.extend_from_slice(&[0xFF, 0xFF, 0, 1]);
    m.extend_from_slice(&(16 + packets.len() as u32).to_be_bytes());
    m.extend_from_slice(&[0, 1, 0xFF, 0xFF]);
    m.extend_from_slice(&(packets.len() as u32).to_be_bytes());
    m.extend_from_slice(packets);
    m
}

fn halfwords(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

#[test]
fn hand_made_packets() {
    // An elevated TVS, a TVS, hail beyond range, and a wind barb (skipped).
    let packets = [
        halfwords(&[26, 4, 40, -8]),
        halfwords(&[12, 8, 4, 4, -4, -4]),
        halfwords(&[19, 10, 8, 8, -999, -999, -999]),
        halfwords(&[4, 10, 1, 0, 0, 90, 20]),
        halfwords(&[2, 6, 0, 0]).into_iter().chain(*b"\"\0").collect(),
    ]
    .concat();
    let symbology = symbology::decode(&layer(&packets), 60).unwrap();
    assert_eq!(symbology.skipped_packets.as_slice(), &[4]);
    assert_eq!(
        symbology.graphics,
        [
            GraphicPacket::Tvs { at: Point::new(10.0, -2.0), elevated: true },
            GraphicPacket::Tvs { at: Point::new(1.0, 1.0), elevated: false },
            GraphicPacket::Tvs { at: Point::new(-1.0, -1.0), elevated: false },
            GraphicPacket::Hail { at: Point::new(2.0, 2.0), poh: None, posh: None, max_size_in: None },
            GraphicPacket::SpecialSymbol { at: Point::new(0.0, 0.0), symbol: "\"".to_owned() },
        ]
    );
}

/// Cut short anywhere, the products fail to parse; they never panic.
#[test]
fn truncated_products_never_panic() {
    for name in ["ktlx-58sti.l3", "ktlx-59hi.l3", "ktlx-141md.l3", "ktlx-61tvs.l3", "kdmx-141md-2024.l3"] {
        let bytes = fixture(name);
        for len in (0..bytes.len()).step_by(7) {
            let _ = radar::parse(&bytes[..len]);
        }
        // Damaged lengths inside the packets, too.
        for at in (150..bytes.len()).step_by(13) {
            let mut damaged = bytes.clone();
            damaged[at] = 0xFF;
            let _ = radar::parse(&damaged);
        }
    }
}

#[test]
fn storm_ids() {
    assert_eq!(id("C0").to_string(), "C0");
    assert_eq!(StormId::parse("c0"), None);
    assert_eq!(StormId::parse("C10"), None);
    assert_eq!(MesoKind::from_point_feature(9), Some(MesoKind::LowBased));
    assert_eq!(MesoKind::from_point_feature(3), Some(MesoKind::Legacy(3)));
    assert_eq!(MesoKind::from_point_feature(5), None);
}

#[test]
fn hail_levels() {
    use darxen_core::storms::{HailInfo, HailLevel};
    let h = |poh, posh, size| HailInfo { poh, posh, max_size_in: size };
    assert_eq!(h(Some(20), Some(0), Some(0)).level(), None);
    assert_eq!(h(None, None, Some(0)).level(), None);
    assert_eq!(h(Some(30), Some(0), Some(0)).level(), Some(HailLevel::Hail));
    assert_eq!(h(Some(100), Some(30), Some(1)).level(), Some(HailLevel::Severe));
    assert_eq!(h(Some(100), Some(70), Some(1)).level(), Some(HailLevel::Large));
    assert_eq!(h(Some(100), Some(50), Some(2)).level(), Some(HailLevel::Large));
}

#[test]
fn scenes_match_frames_by_volume() {
    use darxen_core::storms::scene_for_volume;
    let volumes = [1000, 1300, 1600];
    // The same volume, a SAILS cut later in it, and a gap.
    assert_eq!(scene_for_volume(1300, &volumes), Some(1));
    assert_eq!(scene_for_volume(1450, &volumes), Some(1));
    assert_eq!(scene_for_volume(2200, &volumes), Some(2));
    assert_eq!(scene_for_volume(2201, &volumes), None);
    assert_eq!(scene_for_volume(900, &volumes), None);
}
