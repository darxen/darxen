//! Corner text and legends on real products.
//!
//! Expected values were read by hand from the fixtures' Product Description
//! Blocks (halfwords per ICD 2620001 Figure 3-6 / Table V):
//!
//! | field              | p94r0-sample.sn          | tdwr-base-48nmi-sample.last |
//! |--------------------|--------------------------|-----------------------------|
//! | AWIPS id           | `N0QTBW`                 | `TZ0TPA`                    |
//! | HW16 product       | 94                       | 180                         |
//! | HW17 mode          | 2 (precipitation)        | 2 (precipitation)           |
//! | HW18 VCP           | 0x00D4 = 212             | 90                          |
//! | HW21–23 scan       | 2022-09-18 18:48:32Z     | 2022-09-19 03:22:22Z        |
//! | HW24–26 generated  | 2022-09-18 18:48:51Z     | 2022-09-19 03:23:04Z        |
//! | HW30 elevation ×10 | 5                        | 3                           |
//! | HW31 / HW32        | −320 / 5 (−32 dBZ, 0.5)  | −320 / 5                    |
//! | HW47 max dBZ       | 0x0035 = 53              | 43 (TDWR: not in Table V)   |

use darxen_core::{
    annotation::{
        AnnotationConfig, Corner, Legend, LocalZone, TickLegend, TimeDisplay, VelocityUnits,
        annotate,
    },
    radar::{self, MaxValue, RadarMetadata, RadarRaster, ValueScale, pdb::OperationalMode},
};

/// [`darxen_core::annotation::legend`] for a product with a colour bar.
fn legend(meta: &RadarMetadata, config: &AnnotationConfig, palette: &[u8]) -> Option<TickLegend> {
    darxen_core::annotation::legend(meta, config, palette).map(|l| match l {
        Legend::Ticks(t) => t,
        Legend::Categories(c) => panic!("expected a colour bar, got {c:?}"),
    })
}

fn raster(name: &str) -> RadarRaster {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let product = radar::parse(&std::fs::read(path).unwrap()).unwrap();
    RadarRaster::from_product(&product).unwrap()
}

fn lines(
    meta: &RadarMetadata,
    config: &AnnotationConfig,
    local: Option<&LocalZone>,
    corner: Corner,
) -> Vec<String> {
    annotate(meta, config, local, None)
        .into_iter()
        .find(|b| b.corner == corner)
        .map(|b| b.lines)
        .unwrap_or_default()
}

fn utc_only() -> AnnotationConfig {
    AnnotationConfig {
        time: TimeDisplay::Utc,
        ..Default::default()
    }
}

fn edt() -> LocalZone {
    LocalZone {
        offset_seconds: -4 * 3600,
        abbrev: Some("EDT".into()),
    }
}

#[test]
fn p94_metadata_matches_the_pdb() {
    let meta = raster("p94r0-sample.sn").metadata;
    assert_eq!(meta.site_icao, "KTBW");
    assert_eq!(
        (meta.product_code, meta.vcp, meta.mode),
        (94, 212, OperationalMode::Precipitation)
    );
    assert_eq!(meta.elevation_deg, Some(0.5));
    assert_eq!(meta.volume_scan_epoch, 1_663_526_912); // 2022-09-18T18:48:32Z
    assert_eq!(meta.generation_epoch, Some(1_663_526_931)); // 18:48:51Z
    assert_eq!((meta.volume_scan_number, meta.radar_height_ft), (48, 122));
    assert_eq!(meta.max_value, Some(MaxValue::Reflectivity { dbz: 53.0 }));
    assert_eq!(
        meta.value_scale,
        ValueScale::Linear {
            min: -32.0,
            step: 0.5,
            level_one_folded: false
        }
    );
}

#[test]
fn p94_corner_text() {
    let meta = raster("p94r0-sample.sn").metadata;
    let config = utc_only();
    assert_eq!(
        lines(&meta, &config, None, Corner::TopLeft),
        ["KTBW", "VCP 212 · Precip"]
    );
    assert_eq!(
        lines(&meta, &config, None, Corner::TopRight),
        ["VT 18:48:32Z", "PT 18:48:51Z", "2022-09-18"]
    );
    assert_eq!(
        lines(&meta, &config, None, Corner::BottomLeft),
        ["BR 0.5° · max 53 dBZ"]
    );
    assert!(
        lines(&meta, &config, None, Corner::BottomRight).is_empty(),
        "the app draws next-update"
    );
}

#[test]
fn tdwr_uses_t_prefix_and_its_own_label() {
    let meta = raster("tdwr-base-48nmi-sample.last").metadata;
    assert_eq!(meta.site_icao, "TTPA");
    assert_eq!(
        meta.max_value, None,
        "Table V does not define HW47 for TDWR products"
    );
    let config = utc_only();
    assert_eq!(
        lines(&meta, &config, None, Corner::TopLeft),
        ["TTPA", "VCP 90 · Precip"]
    );
    assert_eq!(
        lines(&meta, &config, None, Corner::BottomLeft),
        ["TBR 0.3°"]
    );
    assert_eq!(
        lines(&meta, &config, None, Corner::TopRight),
        ["VT 03:22:22Z", "PT 03:23:04Z", "2022-09-19"]
    );
}

#[test]
fn each_time_display() {
    let meta = raster("p94r0-sample.sn").metadata;
    let at = |time| AnnotationConfig {
        time,
        ..Default::default()
    };

    assert_eq!(
        lines(
            &meta,
            &at(TimeDisplay::Local),
            Some(&edt()),
            Corner::TopRight
        ),
        ["VT 2:48:32 PM EDT", "PT 2:48:51 PM EDT", "2022-09-18"]
    );
    assert_eq!(
        lines(
            &meta,
            &at(TimeDisplay::Both),
            Some(&edt()),
            Corner::TopRight
        ),
        [
            "VT 18:48:32Z  2:48:32 PM EDT",
            "PT 18:48:51Z  2:48:51 PM EDT",
            "2022-09-18"
        ]
    );
    assert_eq!(
        lines(&meta, &at(TimeDisplay::Utc), Some(&edt()), Corner::TopRight),
        ["VT 18:48:32Z", "PT 18:48:51Z", "2022-09-18"],
        "UTC ignores the zone"
    );
    // Without a zone, Local and Both fall back to UTC.
    assert_eq!(
        lines(&meta, &at(TimeDisplay::Both), None, Corner::TopRight)[0],
        "VT 18:48:32Z"
    );
}

#[test]
fn local_date_differs_from_utc_date() {
    // 03:22:22Z on the 19th is 11:22:22 PM on the 18th in EDT.
    let meta = raster("tdwr-base-48nmi-sample.last").metadata;
    let both = AnnotationConfig::default();
    assert_eq!(
        lines(&meta, &both, Some(&edt()), Corner::TopRight),
        [
            "VT 03:22:22Z  11:22:22 PM EDT",
            "PT 03:23:04Z  11:23:04 PM EDT",
            "2022-09-19Z  2022-09-18 EDT"
        ]
    );
    let local = AnnotationConfig {
        time: TimeDisplay::Local,
        ..Default::default()
    };
    assert_eq!(
        lines(&meta, &local, Some(&edt()), Corner::TopRight)[2],
        "2022-09-18"
    );
}

#[test]
fn zone_without_abbreviation_and_no_generation_time() {
    let mut meta = raster("p94r0-sample.sn").metadata;
    meta.generation_epoch = None;
    let zone = LocalZone {
        offset_seconds: -4 * 3600,
        abbrev: None,
    };
    let local = AnnotationConfig {
        time: TimeDisplay::Local,
        ..Default::default()
    };
    assert_eq!(
        lines(&meta, &local, Some(&zone), Corner::TopRight),
        ["VT 2:48:32 PM UTC\u{2212}4", "2022-09-18"]
    );
}

#[test]
fn show_flags_drop_blocks() {
    let meta = raster("p94r0-sample.sn").metadata;
    let config = AnnotationConfig {
        show_site: false,
        show_times: false,
        ..Default::default()
    };
    let blocks = annotate(&meta, &config, None, None);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].corner, Corner::BottomLeft);
    let none = AnnotationConfig {
        show_product: false,
        ..config
    };
    assert!(annotate(&meta, &none, None, None).is_empty());
}

/// Super-resolution velocity: −63.5 m/s in 0.5 m/s steps, ±70 kt maxima.
fn velocity_meta() -> RadarMetadata {
    let mut meta = raster("p94r0-sample.sn").metadata;
    meta.product_code = 99;
    meta.max_value = Some(MaxValue::Velocity {
        inbound_kt: -64.0,
        outbound_kt: 58.0,
    });
    meta.value_scale = ValueScale::Linear {
        min: -63.5,
        step: 0.5,
        level_one_folded: true,
    };
    meta
}

/// Every level from 2 up opaque.
fn opaque_palette() -> Vec<u8> {
    (0..256)
        .flat_map(|l| [0, 0, 0, if l >= 2 { 255 } else { 0 }])
        .collect()
}

#[test]
fn velocity_units_convert() {
    let meta = velocity_meta();
    let product = |velocity_units| {
        let config = AnnotationConfig {
            velocity_units,
            ..Default::default()
        };
        lines(&meta, &config, None, Corner::BottomLeft).remove(0)
    };
    assert_eq!(product(VelocityUnits::Knots), "BV 0.5° · \u{2212}64/+58 kt");
    assert_eq!(
        product(VelocityUnits::MetersPerSecond),
        "BV 0.5° · \u{2212}33/+30 m/s"
    );
    assert_eq!(product(VelocityUnits::Mph), "BV 0.5° · \u{2212}74/+67 mph");
}

#[test]
fn reflectivity_legend_spans_the_visible_levels() {
    let r = raster("p94r0-sample.sn");
    let scale = legend(&r.metadata, &AnnotationConfig::default(), &r.palette_rgba).unwrap();
    assert_eq!(scale.units, "DBZ");
    // The palette is transparent below 5 dBZ (level 76) and opaque to 94.5 dBZ (255).
    assert_eq!((scale.first_level, scale.last_level), (76, 255));
    let labels: Vec<_> = scale.ticks.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(
        labels,
        ["10", "20", "30", "40", "50", "60", "70", "80", "90"]
    );
    assert_eq!(scale.ticks[0].level, 86);
    for tick in &scale.ticks {
        assert!((scale.first_level..=scale.last_level).contains(&tick.level));
        let value = r.value_of(tick.level).unwrap();
        assert_eq!(value.to_string(), tick.label, "tick on its own value");
    }
    let hidden = AnnotationConfig {
        show_legend: false,
        ..Default::default()
    };
    assert_eq!(legend(&r.metadata, &hidden, &r.palette_rgba), None);
}

#[test]
fn velocity_legend_ticks_per_unit() {
    let meta = velocity_meta();
    let palette = opaque_palette();
    for (units, heading, spacing, first, last) in [
        (VelocityUnits::Knots, "KT", 10, -120, 120),
        (VelocityUnits::MetersPerSecond, "M/S", 5, -60, 60),
        (VelocityUnits::Mph, "MPH", 10, -140, 140),
    ] {
        let config = AnnotationConfig {
            velocity_units: units,
            ..Default::default()
        };
        let scale = legend(&meta, &config, &palette).unwrap();
        assert_eq!(scale.units, heading);
        assert_eq!((scale.first_level, scale.last_level), (2, 255));
        let values: Vec<i32> = scale
            .ticks
            .iter()
            .map(|t| {
                t.label
                    .replace('\u{2212}', "-")
                    .replace('+', "")
                    .parse()
                    .unwrap()
            })
            .collect();
        let expected: Vec<i32> = (first..=last).step_by(spacing).collect();
        assert_eq!(values, expected, "{heading}");
        assert!(scale.ticks.iter().all(|t| (2..=255).contains(&t.level)));
        assert!(
            scale.ticks.windows(2).all(|w| w[0].level < w[1].level),
            "bottom to top"
        );
        let zero = scale.ticks.iter().find(|t| t.label == "0").unwrap();
        assert_eq!(meta.value_scale.value(zero.level), Some(0.0));
    }
}

#[test]
fn legend_skips_ticks_outside_a_narrow_palette() {
    let r = raster("p94r0-sample.sn");
    // Only 22–38 dBZ visible: levels 110..=142.
    let mut palette = vec![0u8; 1024];
    for level in 110..=142 {
        palette[level * 4 + 3] = 255;
    }
    let narrow = legend(&r.metadata, &AnnotationConfig::default(), &palette).unwrap();
    assert_eq!((narrow.first_level, narrow.last_level), (110, 142));
    let labels: Vec<_> = narrow.ticks.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["30"]);
    assert_eq!(
        legend(&r.metadata, &AnnotationConfig::default(), &[0; 1024]),
        None,
        "nothing drawn"
    );
}
