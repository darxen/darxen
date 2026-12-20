//! Smoothing codes and the code palette, on each kind of value scale.

use darxen_core::radar::{
    self, Level, RadarRaster, TexelKind, ValueScale,
    palette::{code_palette, value_color},
};

fn raster(name: &str) -> RadarRaster {
    let path = format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"));
    RadarRaster::from_product(&radar::parse(&std::fs::read(path).unwrap()).unwrap()).unwrap()
}

fn rgba(palette: &[u8], index: u8) -> [u8; 4] {
    let i = usize::from(index) * 4;
    palette[i..i + 4].try_into().unwrap()
}

/// The lowest value gets code 1 and the highest 255; flags and empty
/// levels 0; codes never fall as values rise.
fn assert_codes(scale: &ValueScale, what: &str) {
    let codes = scale.smoothing_codes().unwrap_or_else(|| panic!("{what}: not smoothable"));
    let mut values: Vec<(f32, u8)> = (0..=u8::MAX)
        .filter_map(|level| match scale.classify(level) {
            Level::Value(v) => Some((v, codes[usize::from(level)])),
            _ => {
                assert_eq!(codes[usize::from(level)], 0, "{what}: level {level} is not a value");
                None
            }
        })
        .collect();
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(values.first().unwrap().1, 1, "{what}: the lowest value");
    assert_eq!(values.last().unwrap().1, 255, "{what}: the highest value");
    assert!(values.windows(2).all(|w| w[0].1 <= w[1].1), "{what}: codes rise with values");
}

#[test]
fn codes_follow_values_on_every_scale() {
    for (name, kind) in [
        ("hr-br-153-sample.sn", "Linear"),
        ("zdr-159-sample.sn", "ScaleOffset"),
        ("cr-37-sample.sn", "Thresholds"),
        ("dvl-134-sample.sn", "LogLinear"),
        ("eet-135-sample.sn", "EchoTops"),
    ] {
        let r = raster(name);
        assert!(format!("{:?}", r.metadata.value_scale).starts_with(kind), "{name} is {kind}");
        assert_codes(&r.metadata.value_scale, name);
        assert!(r.smoothable, "{name}");
    }
}

#[test]
fn echo_tops_topped_and_untopped_share_a_code() {
    let scale = raster("eet-135-sample.sn").metadata.value_scale;
    let codes = scale.smoothing_codes().unwrap();
    // Both 22 kft: one untopped, one topped.
    assert_eq!(scale.value(24), Some(22.0));
    assert_eq!(scale.value(152), Some(22.0));
    assert!(scale.is_topped(152));
    assert_eq!(codes[24], codes[152]);
    // In value terms, between 22 kft (level 24) and a topped 12 kft (level
    // 142) is 17 kft: halfway in code, not level 83.
    let range = scale.value_range().unwrap();
    let mid = (f32::from(codes[24]) + f32::from(codes[142])) / 2.0;
    assert!((range.value_of_code(mid.round() as u8) - 17.0).abs() < 0.3);
}

#[test]
fn hca_is_not_smoothable() {
    let r = raster("hca-165-sample.sn");
    assert_eq!(r.metadata.value_scale.smoothing_codes(), None);
    assert!(!r.smoothable);
    assert!(r.code_palette_rgba.iter().all(|&b| b == 0));
    assert_eq!(r.code_palette_rgba.len(), 1024);
}

#[test]
fn the_code_palette_follows_value_color() {
    for name in ["hr-br-153-sample.sn", "zdr-159-sample.sn", "dvl-134-sample.sn", "eet-135-sample.sn"] {
        let r = raster(name);
        let scale = &r.metadata.value_scale;
        let family = radar::product_info::product_info(r.metadata.product_code).unwrap().family;
        let range = scale.value_range().unwrap();
        let codes = scale.smoothing_codes().unwrap();
        let level_code: Vec<u8> = (0..=u8::MAX).filter(|&l| scale.value(l).is_some()).map(|l| codes[usize::from(l)]).collect();
        assert_eq!(rgba(&r.code_palette_rgba, 0), [0; 4], "{name}: code 0");
        for code in 1..=u8::MAX {
            let expected = if level_code.contains(&code) {
                // A level's own code is that level's colour: of the levels
                // on it, the one nearest its centre.
                let centre = range.value_of_code(code);
                let level = (0..=u8::MAX)
                    .filter(|&l| scale.value(l).is_some() && codes[usize::from(l)] == code)
                    .min_by(|&a, &b| {
                        let off = |l: u8| (scale.value(l).unwrap() - centre).abs();
                        off(a).total_cmp(&off(b))
                    })
                    .unwrap();
                rgba(&r.palette_rgba, level)
            } else {
                value_color(family, range.value_of_code(code))
            };
            assert_eq!(rgba(&r.code_palette_rgba, code), expected, "{name}: code {code}");
        }
        assert_eq!(r.code_palette_rgba, code_palette(family, scale));
    }
}

#[test]
fn a_level_keeps_its_colour_at_its_own_code() {
    // N0B's 5 dBZ level is code 75, whose centre is 4.85 dBZ: below the
    // 5 dBZ step, so the level's colour has to win.
    let r = raster("hr-br-153-sample.sn");
    let scale = &r.metadata.value_scale;
    let level = 2 + 74; // 5 dBZ
    assert_eq!(scale.value(level), Some(5.0));
    let code = scale.smoothing_codes().unwrap()[usize::from(level)];
    assert_eq!(code, 75);
    assert!(scale.value_range().unwrap().value_of_code(code) < 5.0);
    assert_eq!(rgba(&r.code_palette_rgba, code), rgba(&r.palette_rgba, level));
    assert_eq!(rgba(&r.code_palette_rgba, code)[3], 0xFF);
}

#[test]
fn level_texels_carry_level_code_and_kind() {
    let r = raster("hr-br-153-sample.sn");
    let texels = r.level_texels();
    let codes = r.metadata.value_scale.smoothing_codes().unwrap();
    assert_eq!(texels.len(), r.levels.len() * 4);
    for (px, &level) in texels.as_chunks::<4>().0.iter().zip(&r.levels) {
        let kind = r.metadata.value_scale.classify(level).texel_kind();
        assert_eq!(*px, [level, codes[usize::from(level)], kind as u8, 0xFF]);
    }
    assert!(r.levels.contains(&0), "has empties");
    let velocity = ValueScale::Linear { min: -63.5, step: 0.5, level_one_folded: true };
    assert_eq!(velocity.classify(1).texel_kind(), TexelKind::Flag);
    assert_eq!(velocity.classify(0).texel_kind(), TexelKind::Empty);
    assert_eq!(velocity.classify(2).texel_kind(), TexelKind::Value);
}
