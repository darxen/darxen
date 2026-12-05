//! The whole-volume raster products: composite reflectivity (37, 38), echo
//! tops (41), VIL (57) and layer reflectivity (66, 67, 90).
//!
//! The samples are KBYX's volume of 2026-11-30 19:38:56Z, showers over the
//! Florida Keys (up to 54 dBZ, tops to 33 kft). `br-94-cr-volume.sn` is the
//! 0.5° base reflectivity from the same volume.

use darxen_core::{
    annotation::{AnnotationConfig, Corner, Legend, annotate, legend},
    radar::{self, LayerKft, Level, MaxValue, ProductFamily, RadarRaster, SweepGeometry, ValueScale, symbology},
};

fn product(name: &str) -> radar::Level3Product {
    let path = format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"));
    radar::parse(&std::fs::read(path).unwrap()).unwrap()
}

fn raster(name: &str) -> RadarRaster {
    RadarRaster::from_product(&product(name)).unwrap()
}

/// (sample, product code, grid size, cell size km).
const GRIDS: [(&str, i16, u32, f32); 7] = [
    ("cr-37-sample.sn", 37, 464, 1.0),
    ("cr-38-sample.sn", 38, 232, 4.0),
    ("et-41-sample.sn", 41, 116, 4.0),
    ("vil-57-sample.sn", 57, 116, 4.0),
    ("lrm-66-sample.sn", 66, 116, 4.0),
    ("lrm-90-sample.sn", 90, 116, 4.0),
    ("apr-67-sample.sn", 67, 116, 4.0),
];

#[test]
fn raster_packets_decode_to_square_grids() {
    for (name, code, size, cell_km) in GRIDS {
        let p = product(name);
        assert_eq!(p.description.product_code, code, "{name}");
        let symbology = p.symbology.as_ref().unwrap();
        assert!(symbology.skipped_packets.is_empty(), "{name}: {:?}", symbology.skipped_packets);
        assert!(symbology.radials.is_empty(), "{name}");
        let grid = &symbology.rasters[0];
        assert_eq!((grid.cols, grid.rows), (size, size), "{name}");
        assert_eq!(grid.levels.len(), (size * size) as usize, "{name}: every row as wide as the first");
        assert!(grid.levels.iter().all(|&l| l < 16), "{name}");

        let r = RadarRaster::from_product(&p).unwrap();
        assert_eq!(r.geometry, SweepGeometry::Grid { cols: size, rows: size, cell_km }, "{name}");
        assert_eq!(r.max_range_km, size as f32 * cell_km / 2.0, "{name}");
        assert_eq!(r.metadata.site_icao, "KBYX", "{name}");
        assert_eq!(r.metadata.elevation_deg, None, "{name}: a whole-volume product");
        assert!(r.levels.iter().any(|&l| l > 1), "{name}: the sample has weather");
    }
}

#[test]
fn a_raster_row_that_is_too_short_is_an_error() {
    // A layer holding a 2-row raster packet: row 0 is 3 cells wide, row 1 is 2.
    let mut block = vec![0xFF, 0xFF, 0x00, 0x01];
    let packet: Vec<u8> = [
        &[0xBA, 0x07, 0x80, 0x00, 0x00, 0xC0][..],
        &[0; 12],
        &[0x00, 0x02, 0x00, 0x02],
        &[0x00, 0x02, 0x21, 0x13],
        &[0x00, 0x02, 0x21, 0x00],
    ]
    .concat();
    let layer = [&[0xFF, 0xFF][..], &(packet.len() as u32).to_be_bytes(), &packet].concat();
    block.extend((10 + layer.len() as u32).to_be_bytes());
    block.extend([0x00, 0x01]);
    block.extend(&layer);
    let err = symbology::decode(&block, 0).unwrap_err();
    assert!(matches!(err, radar::ParseError::RasterRowWidth { row: 1, expected: 3, found: 2 }), "{err}");
}

/// The share of 37's cells of at least 30 dBZ whose spot has a non-empty
/// 0.5° bin within 2 km, with the grid mirrored by `flip`. The whole grid
/// (232 km) counts: the sample's storms are 150–230 km out, with only 10
/// such cells within 100 km.
fn agreement(cr: &RadarRaster, br: &RadarRaster, flip: (f32, f32)) -> f32 {
    let SweepGeometry::Grid { cols, rows, cell_km } = cr.geometry else { panic!("a grid") };
    let (mut cells, mut matched) = (0, 0);
    for row in 0..rows {
        for col in 0..cols {
            let dbz = cr.value_of(cr.level(row as usize, col as usize)).unwrap_or(f32::MIN);
            let east = (col as f32 + 0.5 - cols as f32 / 2.0) * cell_km;
            let north = (rows as f32 / 2.0 - row as f32 - 0.5) * cell_km;
            if dbz < 30.0 {
                continue;
            }
            cells += 1;
            let (east, north) = (east * flip.0, north * flip.1);
            let near = (-4..=4).flat_map(|i| (-4..=4).map(move |j| (i as f32 * 0.5, j as f32 * 0.5)));
            let hit = near.filter(|(de, dn)| de.hypot(*dn) <= 2.0).any(|(de, dn)| {
                br.level_at_km(east + de, north + dn)
                    .is_some_and(|l| matches!(br.metadata.value_scale.classify(l), Level::Value(v) if v > 0.0))
            });
            matched += usize::from(hit);
        }
    }
    assert!(cells > 100, "the sample has {cells} strong cells");
    matched as f32 / cells as f32
}

#[test]
fn composite_reflectivity_lines_up_with_base_reflectivity() {
    let (cr, br) = (raster("cr-37-sample.sn"), raster("br-94-cr-volume.sn"));
    assert_eq!(cr.metadata.volume_scan_epoch, br.metadata.volume_scan_epoch, "the same volume");
    let share = agreement(&cr, &br, (1.0, 1.0));
    assert!(share >= 0.7, "{share}");
    for flip in [(1.0, -1.0), (-1.0, 1.0)] {
        let flipped = agreement(&cr, &br, flip);
        assert!(flipped < share - 0.2, "mirrored {flip:?}: {flipped} vs {share}");
    }
}

#[test]
fn level_values() {
    let lrm = raster("lrm-66-sample.sn");
    let scale = lrm.metadata.value_scale;
    assert!(matches!(scale, ValueScale::Thresholds { factor: 1.0, .. }));
    let values: Vec<_> = (1..=7).map(|l| scale.value(l).unwrap()).collect();
    assert_eq!(values, [5.0, 18.0, 30.0, 41.0, 46.0, 50.0, 57.0]);
    assert!((8..=15).all(|l| scale.classify(l) == Level::Empty), "levels 8–15 are blank");
    assert_eq!(scale.classify(0), Level::Empty, "ND");
    assert_eq!(lrm.metadata.layer, Some(LayerKft { bottom_kft: 24, top_kft: 33 }));
    assert_eq!(raster("apr-67-sample.sn").metadata.layer, Some(LayerKft { bottom_kft: 0, top_kft: 24 }));
    assert_eq!(raster("lrm-90-sample.sn").metadata.layer, Some(LayerKft { bottom_kft: 33, top_kft: 60 }));
    assert_eq!(raster("cr-37-sample.sn").metadata.layer, None);

    let et = raster("et-41-sample.sn");
    assert_eq!(et.value_of(1), Some(0.0), "ET level 1 is 0 kft");
    assert_eq!(et.value_of(15), Some(70.0));
    assert_eq!(et.metadata.max_value, Some(MaxValue::EchoTops { kft: 33.0 }));
    assert_eq!(et.color(1)[3], 255, "0 kft is drawn");

    let vil = raster("vil-57-sample.sn");
    assert_eq!(vil.value_of(1), Some(1.0));
    assert_eq!(vil.value_of(2), Some(5.0));
    assert_eq!(vil.metadata.max_value, Some(MaxValue::Vil { kg_per_m2: 26.0 }));

    let cr = raster("cr-37-sample.sn");
    assert_eq!(cr.value_of(1), Some(5.0));
    assert_eq!(cr.value_of(15), Some(75.0));
    assert_eq!(cr.metadata.max_value, Some(MaxValue::Reflectivity { dbz: 54.0 }));
}

#[test]
fn level_at_km_finds_the_cell() {
    let cr = raster("cr-37-sample.sn");
    // 464 one-kilometre cells: the radar sits on the corner of the middle four.
    let at = |row, col| cr.level(row, col);
    assert_eq!(cr.level_at_km(0.5, 0.5), Some(at(231, 232)), "north-east of the radar");
    assert_eq!(cr.level_at_km(-0.5, -0.5), Some(at(232, 231)), "south-west");
    assert_eq!(cr.level_at_km(-231.5, 231.5), Some(at(0, 0)), "the north-west corner");
    assert_eq!(cr.level_at_km(232.5, 0.0), None, "past the east edge");
    let br = raster("br-94-cr-volume.sn");
    assert!(br.level_at_km(0.0, 500.0).is_none(), "beyond the last bin");
    assert!(br.level_at_km(10.0, 10.0).is_some());
}

fn product_line(r: &RadarRaster) -> String {
    let blocks = annotate(&r.metadata, &AnnotationConfig::default(), None, None);
    blocks.iter().find(|b| b.corner == Corner::BottomLeft).unwrap().lines[0].clone()
}

#[test]
fn product_lines() {
    let lines: Vec<_> = GRIDS.iter().map(|(name, ..)| product_line(&raster(name))).collect();
    assert_eq!(
        lines,
        [
            "CR 124 nmi · max 54 dBZ",
            "CR 248 nmi · max 54 dBZ",
            "ET · max 33 kft",
            "VIL · max 26 kg/m²",
            "LRM mid 24–33 kft · max 50 dBZ",
            "LRM high 33–60 kft · max 31 dBZ",
            "LRM low 0–24 kft (AP removed) · max 54 dBZ",
        ]
    );
}

#[test]
fn legends() {
    let ticks = |name: &str| {
        let r = raster(name);
        let Some(Legend::Ticks(t)) = legend(&r.metadata, &AnnotationConfig::default(), &r.palette_rgba) else {
            panic!("{name}: a tick legend")
        };
        (t.units, t.ticks.into_iter().map(|t| t.label).collect::<Vec<_>>())
    };
    let (units, labels) = ticks("cr-37-sample.sn");
    assert_eq!(units, "DBZ");
    assert_eq!(labels.first().map(String::as_str), Some("5"));
    assert_eq!(labels.len(), 15);
    assert_eq!(ticks("lrm-66-sample.sn"), ("DBZ".to_owned(), ["5", "18", "30", "41", "46", "50", "57"].map(String::from).to_vec()));
    let (units, labels) = ticks("et-41-sample.sn");
    assert_eq!((units.as_str(), labels[0].as_str(), labels.len()), ("KFT", "0", 15));
    let (units, labels) = ticks("vil-57-sample.sn");
    assert_eq!((units.as_str(), labels[0].as_str(), labels[1].as_str()), ("KG/M²", "1", "5"));
}

#[test]
fn families() {
    let family = |name| radar::product_info::product_info(raster(name).metadata.product_code).unwrap().family;
    assert_eq!(family("cr-38-sample.sn"), ProductFamily::CompositeReflectivity);
    assert_eq!(family("apr-67-sample.sn"), ProductFamily::LayerReflectivity);
}
