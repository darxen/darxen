//! The digital echo tops (135) and VIL (134): 1 km polar products that
//! cover the whole volume.
//!
//! The samples are KRTX's volume of 2026-12-19 06:24:42Z, light rain over
//! the Pacific Northwest (tops to 22 kft, VIL to 3.3 kg/m²).
//! `br-94-eet-dvl-volume.sn` is the 0.5° base reflectivity from the same
//! volume.

use darxen_core::{
    annotation::{AnnotationConfig, Corner, Legend, annotate, legend},
    radar::{self, Level, MaxValue, RadarRaster, SweepGeometry, ValueScale, half_float},
};

fn product(name: &str) -> radar::Level3Product {
    let path = format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"));
    radar::parse(&std::fs::read(path).unwrap()).unwrap()
}

fn raster(name: &str) -> RadarRaster {
    RadarRaster::from_product(&product(name)).unwrap()
}

#[test]
fn both_decode_to_one_degree_radials_of_one_kilometre_bins() {
    for (name, code, bins) in [("eet-135-sample.sn", 135, 346), ("dvl-134-sample.sn", 134, 460)] {
        let p = product(name);
        assert_eq!(p.description.product_code, code, "{name}");
        let symbology = p.symbology.as_ref().unwrap();
        assert!(symbology.skipped_packets.is_empty(), "{name}: {:?}", symbology.skipped_packets);
        let radials = &symbology.radials[0];
        assert_eq!((radials.start_angles_deg.len(), radials.bin_count), (360, bins as u16), "{name}");
        assert!(radials.delta_angles_deg.iter().all(|&d| (d - 1.0).abs() < 0.05), "{name}: 1° radials");

        let r = RadarRaster::from_product(&p).unwrap();
        let SweepGeometry::Polar { num_radials: rows, num_bins, bin_size_km, .. } = r.geometry else {
            panic!("{name}: polar")
        };
        assert_eq!((rows, num_bins, bin_size_km), (360, bins, 1.0), "{name}");
        assert_eq!(r.max_range_km, bins as f32, "{name}");
        assert_eq!(r.metadata.site_icao, "KRTX", "{name}");
        assert_eq!(r.metadata.elevation_deg, None, "{name}: no elevation (HW30 is 0)");
        assert!(r.levels.iter().any(|&l| l > 1), "{name}: the sample has weather");
    }
}

#[test]
fn echo_tops_levels() {
    let et = raster("eet-135-sample.sn");
    let scale = et.metadata.value_scale;
    assert_eq!(scale, ValueScale::EchoTops { mask: 0x7F, scale: 1.0, offset: 2.0, topped_mask: 0x80 });
    assert_eq!(scale.classify(24), Level::Value(22.0));
    assert!(!scale.is_topped(24));
    assert_eq!(scale.classify(142), Level::Value(12.0));
    assert!(scale.is_topped(142));
    assert_eq!(scale.classify(2), Level::Value(0.0), "0 kft");
    assert_eq!((scale.classify(0), scale.classify(1)), (Level::Empty, Level::Empty));
    assert!(!scale.is_topped(1) && !scale.is_topped(0));
    assert_eq!(scale.level_of(22.0), Some(24.0));
    assert_eq!(et.color(142), et.color(14), "topped bins are drawn in the untopped colour");
    assert_eq!(et.color(2)[3], 255, "0 kft is drawn");
    assert_eq!(et.metadata.max_value, Some(MaxValue::EchoTops { kft: 22.0 }));
    assert!(et.levels.iter().any(|&l| scale.is_topped(l)), "the sample has topped bins");
}

#[test]
fn vil_levels() {
    assert_eq!(
        [0x59AB, 0x4400, 0x54DC, 0x593E].map(half_float),
        [90.6875, 2.0, 38.875, 83.875]
    );
    assert_eq!(half_float(0x5BB4), 123.25, "the ICD's example");
    assert_eq!(half_float(0x0200), 1.0, "E = 0: 2 × F/1024");
    assert_eq!(half_float(0xC400), -2.0);

    let vil = raster("dvl-134-sample.sn");
    let scale = vil.metadata.value_scale;
    assert_eq!(
        scale,
        ValueScale::LogLinear { lin_scale: 90.6875, lin_offset: 2.0, log_start: 20, log_scale: 38.875, log_offset: 83.875 }
    );
    let near = |level: u8, expected: f32, tolerance: f32| {
        let v = scale.value(level).unwrap();
        assert!((v - expected).abs() <= tolerance, "level {level}: {v} vs {expected}");
        let back = scale.level_of(v).unwrap();
        assert!((back - f32::from(level)).abs() < 1e-3, "level {level} round trips: {back}");
    };
    near(19, 0.1875, 0.001); // linear
    near(20, 0.1934, 0.001); // log
    near(130, 3.28, 0.01);
    near(254, 79.5, 0.5);
    for level in [0, 1, 255] {
        assert_eq!(scale.classify(level), Level::Empty, "level {level}");
    }
    let Some(MaxValue::Vil { kg_per_m2 }) = vil.metadata.max_value else { panic!("a VIL max") };
    assert!((kg_per_m2 - 3.28).abs() < 0.01, "HW47 = 130, a level: {kg_per_m2}");
    assert_eq!(vil.color(83)[3], 0, "below 1 kg/m² (0.98) is transparent");
    assert_eq!(vil.color(84)[3], 255, "1.003 kg/m²");
}

/// The share of VIL bins of at least `min_vil` with 0.5° reflectivity of
/// at least `min_dbz` within 2 km, the VIL mirrored by `flip`.
fn agreement(vil: &RadarRaster, br: &RadarRaster, min_vil: f32, min_dbz: f32, flip: (f32, f32)) -> (usize, f32) {
    let SweepGeometry::Polar { num_radials: rows, num_bins, first_bin_km, bin_size_km } = vil.geometry else { panic!("polar") };
    let (mut bins, mut matched) = (0, 0);
    for row in 0..rows as usize {
        let az = (row as f32 + 0.5) * 360.0 / rows as f32;
        for col in 0..num_bins as usize {
            if vil.value_of(vil.level(row, col)).is_none_or(|v| v < min_vil) {
                continue;
            }
            bins += 1;
            let range = first_bin_km + (col as f32 + 0.5) * bin_size_km;
            let (east, north) = (range * az.to_radians().sin() * flip.0, range * az.to_radians().cos() * flip.1);
            let near = (-4..=4).flat_map(|i| (-4..=4).map(move |j| (i as f32 * 0.5, j as f32 * 0.5)));
            let hit = near.filter(|(de, dn)| de.hypot(*dn) <= 2.0).any(|(de, dn)| {
                br.level_at_km(east + de, north + dn).and_then(|l| br.value_of(l)).is_some_and(|dbz| dbz >= min_dbz)
            });
            matched += usize::from(hit);
        }
    }
    (bins, matched as f32 / bins.max(1) as f32)
}

#[test]
fn vil_lines_up_with_base_reflectivity() {
    let (vil, br) = (raster("dvl-134-sample.sn"), raster("br-94-eet-dvl-volume.sn"));
    assert_eq!(vil.metadata.volume_scan_epoch, br.metadata.volume_scan_epoch, "the same volume");
    // Light rain: too few bins of 5 kg/m² for the spec's 5 kg/m² and
    // 30 dBZ, and at 1 kg/m² 20 dBZ is everywhere (a mirror image matches
    // too). 35 dBZ picks out the heavier showers.
    let (bins, share) = agreement(&vil, &br, 1.0, 35.0, (1.0, 1.0));
    assert!(bins > 100, "the sample has {bins} bins of 1 kg/m² or more");
    assert!(share >= 0.9, "{share}");
    for flip in [(1.0, -1.0), (-1.0, 1.0)] {
        let (_, flipped) = agreement(&vil, &br, 1.0, 35.0, flip);
        assert!(flipped < share - 0.2, "mirrored {flip:?}: {flipped} vs {share}");
    }
}

fn product_line(r: &RadarRaster) -> String {
    let blocks = annotate(&r.metadata, &AnnotationConfig::default(), None, None);
    blocks.iter().find(|b| b.corner == Corner::BottomLeft).unwrap().lines[0].clone()
}

#[test]
fn product_lines() {
    assert_eq!(product_line(&raster("eet-135-sample.sn")), "HR ET · max 22 kft");
    assert_eq!(product_line(&raster("dvl-134-sample.sn")), "HR VIL · max 3.3 kg/m²");
}

#[test]
fn legends() {
    let ticks = |name: &str| {
        let r = raster(name);
        let Some(Legend::Ticks(t)) = legend(&r.metadata, &AnnotationConfig::default(), &r.palette_rgba) else {
            panic!("{name}: a tick legend")
        };
        t
    };
    let et = ticks("eet-135-sample.sn");
    let labels: Vec<_> = et.ticks.iter().map(|t| t.label.as_str()).collect();
    assert_eq!((et.units.as_str(), et.first_level, et.last_level), ("KFT", 2, 71), "the untopped levels");
    assert_eq!(labels, ["0", "10", "20", "30", "40", "50", "60"]);

    let vil = ticks("dvl-134-sample.sn");
    let labels: Vec<_> = vil.ticks.iter().map(|t| t.label.as_str()).collect();
    assert_eq!((vil.units.as_str(), vil.last_level), ("KG/M²", 254));
    assert_eq!(labels, ["1", "2", "5", "10", "20", "50"], "evenly spaced on the log scale");
}

