//! The product selector's products, decoded from live samples.
//!
//! Expected values were read by hand from each sample's Product Description
//! Block (halfwords per ICD 2620001 Figure 3-6, Note 1 and Table V):
//!
//! | sample               | HW16 | HW30 | HW31–46 / HW31–38                                        | HW47 / HW48 |
//! |----------------------|------|------|----------------------------------------------------------|-------------|
//! | `srv-56-sample.sn`   | 56   | 5    | 8002 0140 0132 0124 011A 0114 010A 0101 0000 020A 0214 021A 0224 0232 0240 8003 | −61 / 59 kt |
//! | `sw-30-sample.sn`    | 30   | 5    | 8002 0000 0004 0008 000C 0010 0014 8003 8000 × 8          | 19 kt       |
//! | `zdr-159-sample.sn`  | 159  | 5    | 4180 0000 4300 0000 0000 00FF 0002 0000 (16.0, 128.0)     | −79 / 79    |
//! | `cc-161-sample.sn`   | 161  | 5    | 4396 0000 C272 0000 0000 00FF 0002 0000 (300.0, −60.5)    | —           |
//! | `kdp-163-sample.sn`  | 163  | 5    | 41A0 0000 422C 0000 0000 00F3 0002 0000 (20.0, 43.0)      | —           |
//! | `hca-165-sample.sn`  | 165  | 5    | levels are class codes                                    | —           |
//! | `hr-br-153-sample.sn`| 153  | 5    | FEC0 0005 (−32 dBZ, 0.5)                                  | 59 dBZ      |
//!
//! The 16-level codes: bit 0 (0x8000) marks a flag (2 = ND, 3 = RF, 0 =
//! blank), bit 7 (0x0100) a minus sign and bit 6 (0x0200) a plus sign. The
//! dual-pol floats are IEEE-754 in HW31–32 (scale) and HW33–34 (offset), HW36
//! is the maximum data level and HW37 the leading flag count.
//!
//! WSR-88D samples are from KTBW on 2026-11-20 04:11–04:14Z. The 153 sample
//! is from KDGX in July 2024: tgftp no longer updates its super-resolution
//! directories. The server has no `p19r0` or `p27v0` directories any more
//! either, so the 16-level path is checked on 56 and 30.

use darxen_core::{
    annotation::{AnnotationConfig, Corner, Legend, TickLegend, annotate, legend},
    radar::{
        self, Level, MaxValue, ProductFamily, RadarRaster, SweepGeometry, ValueScale,
        palette::{self, RANGE_FOLDED},
        product_info::{PRODUCTS, Units},
    },
};

const KT: f32 = 1852.0 / 3600.0;

/// A polar sweep's radials, bins and bin size.
fn polar(r: &RadarRaster) -> (u32, u32, f32) {
    match r.geometry {
        SweepGeometry::Polar { num_radials, num_bins, bin_size_km, .. } => (num_radials, num_bins, bin_size_km),
        SweepGeometry::Grid { .. } => panic!("product {} is a grid", r.metadata.product_code),
    }
}

fn product(name: &str) -> radar::Level3Product {
    let path = format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"));
    radar::parse(&std::fs::read(path).unwrap()).unwrap()
}

fn raster(name: &str) -> RadarRaster {
    RadarRaster::from_product(&product(name)).unwrap()
}

fn product_line(r: &RadarRaster) -> String {
    annotate(&r.metadata, &AnnotationConfig::default(), None, None)
        .into_iter()
        .find(|b| b.corner == Corner::BottomLeft)
        .unwrap()
        .lines
        .remove(0)
}

fn tick_legend(r: &RadarRaster) -> TickLegend {
    match legend(&r.metadata, &AnnotationConfig::default(), &r.palette_rgba).unwrap() {
        Legend::Ticks(t) => t,
        Legend::Categories(c) => panic!("expected ticks, got {c:?}"),
    }
}

fn labels(l: &TickLegend) -> Vec<String> {
    l.ticks.iter().map(|t| t.label.replace('\u{2212}', "-")).collect()
}

#[test]
fn srv_thresholds_decode_level_by_level() {
    let r = raster("srv-56-sample.sn");
    assert_eq!((r.metadata.product_code, polar(&r).1, polar(&r).2), (56, 230, 1.0));
    let kt: [Option<f32>; 16] = [
        None, Some(-64.0), Some(-50.0), Some(-36.0), Some(-26.0), Some(-20.0), Some(-10.0), Some(-1.0),
        Some(0.0), Some(10.0), Some(20.0), Some(26.0), Some(36.0), Some(50.0), Some(64.0), None,
    ];
    for (level, kt) in kt.iter().enumerate() {
        assert_eq!(r.value_of(level as u8), kt.map(|v| v * KT), "level {level}");
    }
    assert_eq!(r.metadata.value_scale.classify(0), Level::Empty, "ND");
    assert_eq!(r.metadata.value_scale.classify(15), Level::RangeFolded);
    assert_eq!(r.color(15), RANGE_FOLDED);
    assert_eq!(r.color(0)[3], 0);
    assert_eq!(r.metadata.max_value, Some(MaxValue::Velocity { inbound_kt: -61.0, outbound_kt: 59.0 }));
    assert_eq!(product_line(&r), "SRV 0.5° · \u{2212}61/+59 kt");

    let l = tick_legend(&r);
    assert_eq!((l.units.as_str(), l.first_level, l.last_level), ("KT", 1, 14));
    assert_eq!(
        labels(&l),
        ["-64", "-50", "-36", "-26", "-20", "-10", "-1", "0", "+10", "+20", "+26", "+36", "+50", "+64"]
    );
}

#[test]
fn spectrum_width_is_an_eight_level_threshold_product() {
    let r = raster("sw-30-sample.sn");
    assert_eq!((r.metadata.product_code, polar(&r).1), (30, 230));
    let kt = [None, Some(0.0), Some(4.0), Some(8.0), Some(12.0), Some(16.0), Some(20.0), None];
    for (level, kt) in kt.iter().enumerate() {
        assert_eq!(r.value_of(level as u8), kt.map(|v| v * KT), "level {level}");
    }
    assert_eq!(r.metadata.value_scale.classify(7), Level::RangeFolded);
    for blank in 8..16 {
        assert_eq!(r.metadata.value_scale.classify(blank), Level::Empty, "level {blank} is blank");
    }
    assert_eq!(r.metadata.max_value, Some(MaxValue::SpectrumWidth { kt: 19.0 }));
    assert_eq!(product_line(&r), "SW 0.5° · max 19 kt");
    assert_eq!(labels(&tick_legend(&r)), ["0", "4", "8", "12", "16", "20"]);
}

#[test]
fn dual_pol_scale_and_offset_come_from_the_header() {
    for (name, code, scale, offset, last, units) in [
        ("zdr-159-sample.sn", 159, 16.0, 128.0, 255, Units::Db),
        ("cc-161-sample.sn", 161, 300.0, -60.5, 255, Units::Unitless),
        ("kdp-163-sample.sn", 163, 20.0, 43.0, 243, Units::DegreesPerKm),
    ] {
        let r = raster(name);
        assert_eq!((r.metadata.product_code, polar(&r).1, polar(&r).2), (code, 1200, 0.25), "{name}");
        assert_eq!(
            r.metadata.value_scale,
            ValueScale::ScaleOffset { scale, offset, first_data_level: 2, last_data_level: last, factor: 1.0 },
            "{name}"
        );
        assert_eq!(radar::product_info::product_info(code).unwrap().units, units);
        assert_eq!(r.metadata.value_scale.classify(1), Level::RangeFolded, "{name}");
    }
    assert_eq!(raster("zdr-159-sample.sn").value_of(128), Some(0.0));
    assert_eq!(raster("cc-161-sample.sn").value_of(255), Some(315.5 / 300.0));
    assert_eq!(raster("kdp-163-sample.sn").value_of(243), Some(10.0));
    assert_eq!(raster("kdp-163-sample.sn").metadata.value_scale.classify(250), Level::Empty, "past HW36");

    // A header with other floats decodes differently: the constants are
    // never assumed.
    let mut p = product("zdr-159-sample.sn");
    let [hi, lo] = [(32.0f32.to_bits() >> 16) as u16, 32.0f32.to_bits() as u16];
    p.description.thresholds[0] = hi;
    p.description.thresholds[1] = lo;
    let rescaled = RadarRaster::from_product(&p).unwrap();
    assert_eq!(rescaled.value_of(160), Some(1.0), "(160 − 128) / 32");
    assert_eq!(raster("zdr-159-sample.sn").value_of(160), Some(2.0), "(160 − 128) / 16");
}

#[test]
fn dual_pol_annotations_and_legends() {
    let zdr = raster("zdr-159-sample.sn");
    assert_eq!(
        zdr.metadata.max_value,
        Some(MaxValue::DifferentialReflectivity { min_db: -7.9, max_db: 7.9 })
    );
    assert_eq!(product_line(&zdr), "ZDR 0.5° · \u{2212}7.9/+7.9 dB");
    let l = tick_legend(&zdr);
    assert_eq!(l.units, "DB");
    assert_eq!(labels(&l), ["-6", "-4", "-2", "0", "+2", "+4", "+6"]);

    let cc = raster("cc-161-sample.sn");
    assert_eq!(product_line(&cc), "CC 0.5°");
    let l = tick_legend(&cc);
    assert_eq!(l.units, "CC");
    assert_eq!(labels(&l), ["0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1.0"]);
    for tick in &l.ticks {
        let value = cc.value_of(tick.level).unwrap();
        assert!((value - tick.label.parse::<f32>().unwrap()).abs() < 0.002, "{} at {value}", tick.label);
    }

    let kdp = raster("kdp-163-sample.sn");
    assert_eq!(product_line(&kdp), "KDP 0.5°");
    let l = tick_legend(&kdp);
    assert_eq!(l.units, "°/KM");
    assert_eq!(labels(&l), ["-2", "0", "+2", "+4", "+6", "+8", "+10"]);
}

#[test]
fn hca_classes_make_a_categorical_legend() {
    let r = raster("hca-165-sample.sn");
    assert_eq!(r.metadata.value_scale, ValueScale::Categorical);
    assert_eq!(product_line(&r), "HCA 0.5°");
    assert_eq!(r.metadata.value_scale.classify(60), Level::Category(60));
    assert_eq!(r.color(60), palette::hca_class(60).unwrap().color);
    assert_eq!(r.color(0)[3], 0, "below threshold");
    assert_eq!(r.color(65)[3], 0, "not a class");
    let Some(Legend::Categories(l)) = legend(&r.metadata, &AnnotationConfig::default(), &r.palette_rgba) else {
        panic!("HCA has a categorical legend");
    };
    assert_eq!(l.units, "HCA");
    let codes: Vec<_> = l.entries.iter().map(|e| (e.level, e.short.as_str())).collect();
    assert_eq!(
        codes,
        [
            (10, "BI"), (20, "GC"), (30, "IC"), (40, "DS"), (50, "WS"), (60, "RA"), (70, "HR"),
            (80, "BD"), (90, "GR"), (100, "HA"), (110, "LH"), (120, "GH"), (140, "UK"), (150, "RF"),
        ]
    );
    assert_eq!(l.entries[5].long, "Light / moderate rain");
}

#[test]
fn super_resolution_reflectivity() {
    let r = raster("hr-br-153-sample.sn");
    assert_eq!(r.metadata.site_icao, "KDGX");
    assert_eq!((r.metadata.product_code, polar(&r)), (153, (720, 1840, 0.25)));
    assert_eq!(r.metadata.value_scale, ValueScale::Linear { min: -32.0, step: 0.5, level_one_folded: false });
    assert_eq!(product_line(&r), "HR BR 0.5° · max 59 dBZ");
}

/// A representative scale for each family, as its products' PDBs give.
fn typical_scale(family: ProductFamily) -> ValueScale {
    match family {
        ProductFamily::Reflectivity => ValueScale::Linear { min: -32.0, step: 0.5, level_one_folded: false },
        ProductFamily::Velocity => ValueScale::Linear { min: -63.5, step: 0.5, level_one_folded: true },
        ProductFamily::StormRelativeVelocity | ProductFamily::SpectrumWidth => ValueScale::Thresholds {
            codes: [
                0x8002, 0x0140, 0x0132, 0x0124, 0x011A, 0x0114, 0x010A, 0x0101, 0x0000, 0x020A, 0x0214, 0x021A,
                0x0224, 0x0232, 0x0240, 0x8003,
            ],
            factor: KT,
        },
        ProductFamily::DifferentialReflectivity => {
            ValueScale::ScaleOffset { scale: 16.0, offset: 128.0, first_data_level: 2, last_data_level: 255, factor: 1.0 }
        }
        ProductFamily::CorrelationCoefficient => {
            ValueScale::ScaleOffset { scale: 300.0, offset: -60.5, first_data_level: 2, last_data_level: 255, factor: 1.0 }
        }
        ProductFamily::SpecificDifferentialPhase => {
            ValueScale::ScaleOffset { scale: 20.0, offset: 43.0, first_data_level: 2, last_data_level: 243, factor: 1.0 }
        }
        ProductFamily::HydrometeorClass => ValueScale::Categorical,
        // The grids' 16 levels: ND, then 5–75 dBZ, 0–70 kft or 1–70 kg/m².
        ProductFamily::CompositeReflectivity => ValueScale::Thresholds {
            codes: std::array::from_fn(|n| if n == 0 { 0x8002 } else { 5 * n as u16 }),
            factor: 1.0,
        },
        ProductFamily::EchoTops => ValueScale::Thresholds {
            codes: std::array::from_fn(|n| if n == 0 { 0x8002 } else { 5 * (n as u16 - 1) }),
            factor: 1.0,
        },
        ProductFamily::Vil => ValueScale::Thresholds {
            codes: std::array::from_fn(|n| match n {
                0 => 0x8002,
                1 => 1,
                n => 5 * (n as u16 - 1),
            }),
            factor: 1.0,
        },
        // Eight levels, the rest blank.
        ProductFamily::LayerReflectivity => ValueScale::Thresholds {
            codes: [
                0x8002, 5, 18, 30, 41, 46, 50, 57, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000,
            ],
            factor: 1.0,
        },
        // DTA's: 0.04 in steps, from a trace.
        ProductFamily::Precipitation => {
            ValueScale::ScaleOffset { scale: 0.25, offset: 0.0, first_data_level: 1, last_data_level: 255, factor: 0.01 }
        }
        // As decoded: 0.01 in/h steps.
        ProductFamily::PrecipitationRate => {
            ValueScale::ScaleOffset { scale: 100.0, offset: 1.0, first_data_level: 1, last_data_level: 255, factor: 1.0 }
        }
    }
}

#[test]
fn every_product_has_a_palette_that_draws_its_data() {
    for p in PRODUCTS {
        let scale = typical_scale(p.family);
        let pal = palette::palette(p.family, &scale);
        assert_eq!(pal.len(), 1024, "{}", p.code);
        let mut drawn = 0;
        for level in 0..=255u8 {
            let alpha = pal[usize::from(level) * 4 + 3];
            match scale.classify(level) {
                // Reflectivity below 5 dBZ is clear air, transparent by design.
                Level::Value(v) if p.family == ProductFamily::Reflectivity && v < 5.0 => assert_eq!(alpha, 0),
                // So are the precipitation estimates' traces.
                Level::Value(v) if ProductFamily::PRECIPITATION.contains(&p.family) && v < 0.01 => {
                    assert_eq!(alpha, 0)
                }
                Level::Value(v) => assert_eq!(alpha, 255, "product {} level {level} ({v})", p.code),
                Level::RangeFolded => assert_eq!(&pal[usize::from(level) * 4..][..4], &RANGE_FOLDED),
                Level::Empty => assert_eq!(alpha, 0, "product {} flag level {level}", p.code),
                Level::Category(_) => {}
            }
            drawn += usize::from(alpha > 0);
        }
        assert!(drawn >= 7, "product {} draws something", p.code);
    }
}
