//! The dual-pol precipitation estimates: the rate (176, packet 28) and the
//! accumulations (170 one hour, 172 storm total, 173 user-selectable).
//!
//! The samples are KRTX's volume of 2026-12-19 06:31:53Z, rain over western
//! Washington and Oregon: `dpr-176`, `daa-170` and `dta-172` from that
//! volume, `du3-173` the 3 hours to 06Z, and `du6-173` the 24 hours to 12Z
//! the day before.
//!
//! These copies, from the AWS bucket, are not quite the ones the
//! precipitation spec measured: DPR's maximum is 1.896 in/h (HW47 and the
//! data agree) and DAA's scale is 4.327, not 3.938. The scale and offset
//! change from product to product, so the tests read them as they are.

use darxen_core::{
    annotation::{AnnotationConfig, Corner, Legend, LocalZone, TimeDisplay, annotate, legend},
    radar::{
        self, Level, MaxValue, PrecipPeriod, RadarRaster, SweepGeometry, ValueScale,
        symbology::{PACKET_GENERIC, RadialEncoding},
    },
};

fn read(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn product(name: &str) -> radar::Level3Product {
    radar::parse(&read(name)).unwrap()
}

fn raster(name: &str) -> RadarRaster {
    RadarRaster::from_product(&product(name)).unwrap()
}

/// Unix seconds of a UTC date and time.
fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
    chrono::NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, s).unwrap().and_utc().timestamp()
}

const ALL: [(&str, i16); 5] = [
    ("dpr-176-sample.sn", 176),
    ("daa-170-sample.sn", 170),
    ("dta-172-sample.sn", 172),
    ("du3-173-sample.sn", 173),
    ("du6-173-sample.sn", 173),
];

#[test]
fn every_product_is_quarter_kilometre_radials_with_no_elevation() {
    for (name, code) in ALL {
        let p = product(name);
        assert_eq!(p.description.product_code, code, "{name}");
        assert!(p.symbology.as_ref().unwrap().skipped_packets.is_empty(), "{name}");
        let r = RadarRaster::from_product(&p).unwrap();
        let SweepGeometry::Polar { num_radials, num_bins, first_bin_km, bin_size_km } = r.geometry else {
            panic!("{name}: polar")
        };
        assert_eq!((num_radials, num_bins, first_bin_km, bin_size_km), (360, 920, 0.0, 0.25), "{name}");
        assert_eq!(r.metadata.site_icao, "KRTX", "{name}");
        assert_eq!(r.metadata.elevation_deg, None, "{name}");
        assert!(r.smoothable, "{name}");
    }
}

#[test]
fn packet_28_decodes_to_radials() {
    let p = product("dpr-176-sample.sn");
    let radials = &p.symbology.as_ref().unwrap().radials[0];
    assert_eq!(radials.encoding, RadialEncoding::Generic);
    assert_eq!((radials.start_angles_deg.len(), radials.bin_count, radials.first_bin), (360, 920, 0));
    assert_eq!((radials.start_angles_deg[1], radials.delta_angles_deg[1]), (1.0, 1.0));
    assert_eq!(radials.levels.iter().filter(|&&l| l > 0).count(), 185_998);
    assert_eq!(radials.levels.iter().max(), Some(&191), "1.896 in/h: 1.90");

    let r = RadarRaster::from_product(&p).unwrap();
    let scale = r.metadata.value_scale;
    assert_eq!(scale.classify(0), Level::Empty);
    assert_eq!(scale.value(191), Some(1.9));
    assert_eq!(scale.value(255), Some(2.54), "faster rates saturate");
    assert_eq!(scale.value(1), Some(0.0), "under 0.005 in/h");
    assert_eq!(r.color(1)[3], 0, "below the first step: not drawn");
    assert_eq!(r.color(2)[3], 255, "0.01 in/h");
    assert_eq!(r.metadata.max_value, Some(MaxValue::PrecipitationRate { inches_per_hour: 1.896 }));
    assert_eq!(r.metadata.period, None);
}

#[test]
fn a_broken_packet_28_is_an_error_not_a_panic() {
    let file = read("dpr-176-sample.sn");
    let framed = radar::wmo::frame(&file).unwrap();
    let message = radar::compression::materialize_payload(framed.message).unwrap().into_owned();
    let (_, pdb) = radar::parse_headers(framed.message).unwrap();
    let offset = pdb.symbology_offset as usize * 2;
    // Block header (10 bytes), layer header (6), then the packet.
    let packet = offset + 16;
    assert_eq!(u16::from_be_bytes([message[packet], message[packet + 1]]), PACKET_GENERIC);
    let decode = |m: &[u8]| radar::symbology::decode(m, pdb.symbology_offset);
    assert!(decode(&message).is_ok());

    // Cut off mid-radial.
    assert!(decode(&message[..message.len() / 2]).is_err());
    // The packet's own length shortened: its data runs out first.
    let mut short = message.clone();
    let len = u32::from_be_bytes(short[packet + 4..packet + 8].try_into().unwrap());
    short[packet + 4..packet + 8].copy_from_slice(&(len / 3).to_be_bytes());
    assert!(decode(&short).is_err());
    // The name's length past the packet's end.
    let mut long = message.clone();
    long[packet + 8..packet + 12].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());
    assert!(decode(&long).is_err());
}

#[test]
fn accumulation_levels_are_inches() {
    let daa = raster("daa-170-sample.sn");
    let scale = daa.metadata.value_scale;
    let ValueScale::ScaleOffset { factor, first_data_level, last_data_level, .. } = scale else { panic!("{scale:?}") };
    assert_eq!((factor, first_data_level, last_data_level), (0.01, 1, 255));
    assert!((scale.value(1).unwrap() - 0.001).abs() < 1e-4, "a trace");
    assert!((scale.value(255).unwrap() - 0.588).abs() < 1e-3, "scale 4.327, offset 0.567");
    assert_eq!(scale.classify(0), Level::Empty);
    assert_eq!(daa.color(1)[3], 0, "under 0.01 in: not drawn");
    assert_eq!(daa.metadata.max_value, Some(MaxValue::Precipitation { inches: 0.6 }));

    let dta = raster("dta-172-sample.sn");
    assert!((dta.metadata.value_scale.value(205).unwrap() - 8.2).abs() < 1e-4);
    assert!((dta.metadata.value_scale.value(1).unwrap() - 0.04).abs() < 1e-4);
    assert_eq!(dta.metadata.max_value, Some(MaxValue::Precipitation { inches: 8.2 }));
    for name in ["du3-173-sample.sn", "du6-173-sample.sn"] {
        assert_eq!(raster(name).metadata.value_scale.classify(0), Level::Empty, "{name}");
    }
}

#[test]
fn periods_come_from_the_header() {
    let period = |name| raster(name).metadata.period;
    assert_eq!(period("du3-173-sample.sn"), Some(PrecipPeriod::Hours { hours: 3, end_epoch: utc(2026, 12, 19, 6, 0, 0) }));
    assert_eq!(period("du6-173-sample.sn"), Some(PrecipPeriod::Hours { hours: 24, end_epoch: utc(2026, 12, 18, 12, 0, 0) }));
    let Some(PrecipPeriod::StormTotal { start_epoch, end_epoch }) = period("dta-172-sample.sn") else { panic!() };
    assert_eq!(start_epoch, utc(2026, 12, 16, 13, 19, 0));
    // The end is HW48/49: 06:38, when the volume's accumulation was cut,
    // after its 06:31:53 start.
    assert_eq!(end_epoch, utc(2026, 12, 19, 6, 38, 0));
    assert_eq!(period("daa-170-sample.sn"), Some(PrecipPeriod::Hours { hours: 1, end_epoch: utc(2026, 12, 19, 6, 38, 0) }));
}

fn product_line(name: &str, time: TimeDisplay) -> String {
    let config = AnnotationConfig { time, ..AnnotationConfig::default() };
    let pst = LocalZone { offset_seconds: -8 * 3600, abbrev: Some("PST".to_owned()) };
    let blocks = annotate(&raster(name).metadata, &config, Some(&pst), None);
    blocks.into_iter().find(|b| b.corner == Corner::BottomLeft).unwrap().lines.remove(0)
}

#[test]
fn product_lines_name_the_period() {
    let lines: Vec<_> = ALL.iter().map(|(name, _)| product_line(name, TimeDisplay::Both)).collect();
    assert_eq!(
        lines,
        [
            "RATE · max 1.90 in/h",
            "PRECIP 1 h · max 0.6 in",
            "PRECIP storm total since 5:19 AM PST Dec 16 · max 8.2 in",
            "PRECIP 3 h to 10:00 PM PST · max 1.3 in",
            // Its own scan was 4:09 AM Dec 18: no date.
            "PRECIP 24 h to 4:00 AM PST · max 4.1 in",
        ]
    );
    let lines: Vec<_> = ALL.iter().map(|(name, _)| product_line(name, TimeDisplay::Utc)).collect();
    assert_eq!(
        lines,
        [
            "RATE · max 1.90 in/h",
            "PRECIP 1 h · max 0.6 in",
            "PRECIP storm total since 13:19Z Dec 16 · max 8.2 in",
            "PRECIP 3 h to 06:00Z · max 1.3 in",
            "PRECIP 24 h to 12:00Z · max 4.1 in",
        ]
    );
}

#[test]
fn legends_tick_every_step() {
    let ticks = |name| {
        let r = raster(name);
        let Some(Legend::Ticks(t)) = legend(&r.metadata, &AnnotationConfig::default(), &r.palette_rgba) else {
            panic!("{name}")
        };
        (t.units, t.ticks.into_iter().map(|t| t.label).collect::<Vec<_>>())
    };
    let (units, labels) = ticks("dta-172-sample.sn");
    assert_eq!(units, "IN");
    assert_eq!(labels, ["0.01", "0.1", "0.25", "0.5", "0.75", "1", "1.5", "2", "2.5", "3", "4", "6"]);
    let (units, labels) = ticks("dpr-176-sample.sn");
    assert_eq!(units, "IN/H");
    assert_eq!(labels, ["0.01", "0.05", "0.1", "0.25", "0.5", "0.75", "1", "1.5", "2", "2.5"], "to 2.54");
    let (_, labels) = ticks("daa-170-sample.sn");
    assert_eq!(labels.last().map(String::as_str), Some("0.5"), "DAA's scale stops at 0.59 in");
}

#[test]
fn a_dry_period_is_an_empty_sweep() {
    // KRGX's 3 hours to 01Z on 2026-12-21: a "null product", its one layer
    // a text packet saying no precipitation was detected.
    let p = product("du3-173-null.sn");
    let symbology = p.symbology.as_ref().unwrap();
    assert!(symbology.radials.is_empty() && !symbology.graphics.is_empty());
    let r = RadarRaster::from_product(&p).unwrap();
    assert_eq!(
        r.geometry,
        SweepGeometry::Polar { num_radials: 360, num_bins: 920, first_bin_km: 0.0, bin_size_km: 0.25 }
    );
    assert_eq!(r.max_range_km, 230.0);
    assert!(r.levels.iter().all(|&l| l == 0));
    assert_eq!(r.metadata.site_icao, "KRGX");
    assert!(matches!(r.metadata.period, Some(PrecipPeriod::Hours { hours: 3, .. })));
    assert_eq!(r.metadata.max_value, Some(MaxValue::Precipitation { inches: 0.0 }));
    // Other products still need their radials.
    let mut no_radials = product("daa-170-sample.sn");
    no_radials.description.product_code = 94;
    no_radials.symbology.as_mut().unwrap().radials.clear();
    assert!(RadarRaster::from_product(&no_radials).is_err());
}
