//! Every product's colours, in one place: level → straight-alpha RGBA.
//!
//! [`palette`] walks a frame's 256 levels through its [`ValueScale`]: data
//! levels get the family's colour for their value, range-folded levels the
//! shared purple, HCA classes their fixed colour, and every flag level
//! (below threshold, no data, blank) is transparent. The app and
//! `darxen-render` both draw with the palette a raster carries, so they
//! always agree.

use super::{
    product_info::ProductFamily,
    raster::{Level, ValueScale},
};

/// Range-folded data (purple), on every product that flags it.
pub const RANGE_FOLDED: [u8; 4] = [0x77, 0x00, 0x7D, 0xFF];
pub const TRANSPARENT: [u8; 4] = [0; 4];

/// The 256-entry straight-alpha palette for `family` drawn on `scale`.
pub fn palette(family: ProductFamily, scale: &ValueScale) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 * 4);
    for level in 0..=u8::MAX {
        let rgba = match scale.classify(level) {
            Level::Value(v) => value_color(family, v),
            Level::RangeFolded => RANGE_FOLDED,
            Level::Category(code) => hca_class(code).map_or(TRANSPARENT, |c| c.color),
            Level::Empty => TRANSPARENT,
        };
        out.extend_from_slice(&rgba);
    }
    out
}

/// The 256-entry straight-alpha palette for `family` drawn on `scale`,
/// indexed by smoothing code (see [`ValueScale::smoothing_codes`]): code 0
/// is transparent, and code `c` is the colour of
/// [`super::raster::ValueRange::value_of_code`]. All transparent when the scale can't be
/// smoothed.
///
/// A code that a level maps to takes that level's own colour, so a texel
/// keeps its colour at its centre. A code is up to half a step off its
/// level's value: N0B's 5 dBZ level is code 75, whose centre is 4.85 dBZ,
/// below the 5 dBZ colour step.
pub fn code_palette(family: ProductFamily, scale: &ValueScale) -> Vec<u8> {
    let mut out = vec![0u8; 256 * 4];
    let (Some(range), Some(codes)) = (scale.value_range(), scale.smoothing_codes()) else {
        return out;
    };
    for code in 1..=u8::MAX {
        let i = usize::from(code) * 4;
        out[i..i + 4].copy_from_slice(&value_color(family, range.value_of_code(code)));
    }
    // Where several levels share a code (VIL's low levels are finer than
    // a code), the level nearest the code's centre.
    let mut nearest = [f32::INFINITY; 256];
    for level in 0..=u8::MAX {
        if let Level::Value(v) = scale.classify(level) {
            let code = codes[usize::from(level)];
            let off = (v - range.value_of_code(code)).abs();
            if off < nearest[usize::from(code)] {
                nearest[usize::from(code)] = off;
                let i = usize::from(code) * 4;
                out[i..i + 4].copy_from_slice(&value_color(family, v));
            }
        }
    }
    out
}

/// The colour of value `v` (in the family's units, see
/// [`super::product_info::Units`]).
pub fn value_color(family: ProductFamily, v: f32) -> [u8; 4] {
    match family {
        ProductFamily::Reflectivity | ProductFamily::CompositeReflectivity | ProductFamily::LayerReflectivity => {
            reflectivity(v)
        }
        ProductFamily::Velocity | ProductFamily::StormRelativeVelocity => velocity(v),
        ProductFamily::SpectrumWidth => ramp(&SPECTRUM_WIDTH, v),
        ProductFamily::DifferentialReflectivity => ramp(&ZDR, v),
        ProductFamily::CorrelationCoefficient => correlation(v),
        ProductFamily::SpecificDifferentialPhase => ramp(&KDP, v),
        // HCA levels are classes, not values.
        ProductFamily::HydrometeorClass => TRANSPARENT,
        ProductFamily::EchoTops => steps(&ECHO_TOPS, v),
        ProductFamily::Vil => steps(&VIL, v),
        ProductFamily::Precipitation => steps(&PRECIPITATION, v),
        ProductFamily::PrecipitationRate => steps(&PRECIPITATION_RATE, v),
    }
}

/// The colour steps of the precipitation estimates: light to dark greens
/// for light amounts, yellow and orange through an inch or so, reds,
/// then magenta, purple and white for the heaviest. Not tied to the
/// reflectivity colours, so heavy rain reads as heavy whatever the
/// reflectivity was. Nothing is drawn below the first step, which hides
/// the trace levels that would otherwise colour the whole disc.
const PRECIP_COLORS: [[u8; 3]; 12] = [
    [0xAA, 0xEE, 0xAA],
    [0x55, 0xCC, 0x55],
    [0x22, 0xA0, 0x22],
    [0x0F, 0x6E, 0x0F],
    [0xF0, 0xF0, 0x00],
    [0xF0, 0xB4, 0x00],
    [0xF0, 0x78, 0x00],
    [0xE0, 0x00, 0x00],
    [0xA0, 0x00, 0x00],
    [0xE0, 0x00, 0xE0],
    [0x90, 0x00, 0xC0],
    [0xFF, 0xFF, 0xFF],
];

/// Where the accumulation steps start, inches.
pub const PRECIPITATION_STEPS: [f32; 12] = [0.01, 0.10, 0.25, 0.50, 0.75, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 6.0];

/// Where the rate steps start, inches per hour.
pub const PRECIPITATION_RATE_STEPS: [f32; 12] = [0.01, 0.05, 0.10, 0.25, 0.50, 0.75, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0];

const PRECIPITATION: [(f32, [u8; 3]); 12] = zip_steps(PRECIPITATION_STEPS);
const PRECIPITATION_RATE: [(f32, [u8; 3]); 12] = zip_steps(PRECIPITATION_RATE_STEPS);

const fn zip_steps(at: [f32; 12]) -> [(f32, [u8; 3]); 12] {
    let mut out = [(0.0, [0; 3]); 12];
    let mut i = 0;
    while i < 12 {
        out[i] = (at[i], PRECIP_COLORS[i]);
        i += 1;
    }
    out
}

/// The colour of the highest stop at or below `v`; transparent below the
/// first.
fn steps(stops: &[(f32, [u8; 3])], v: f32) -> [u8; 4] {
    stops
        .iter()
        .rev()
        .find(|(threshold, _)| v >= *threshold)
        .map_or(TRANSPARENT, |&(_, [r, g, b])| [r, g, b, 0xFF])
}

/// Echo tops, kft, after the NWS ET colours: grey for shallow echoes,
/// blues and greens up to 20 kft, yellow and orange through the 30s, reds
/// in the 40s, then magenta, purple and white for the tallest storms.
const ECHO_TOPS: [(f32, [u8; 3]); 13] = [
    (0.0, [0x76, 0x76, 0x76]),
    (5.0, [0x00, 0xA0, 0xF0]),
    (10.0, [0x00, 0x60, 0xE0]),
    (15.0, [0x00, 0xC8, 0x00]),
    (20.0, [0x00, 0x90, 0x00]),
    (25.0, [0xF0, 0xF0, 0x00]),
    (30.0, [0xE0, 0xB0, 0x00]),
    (35.0, [0xFF, 0x80, 0x00]),
    (40.0, [0xFF, 0x00, 0x00]),
    (45.0, [0xC0, 0x00, 0x00]),
    (50.0, [0xFF, 0x00, 0xFF]),
    (55.0, [0x98, 0x54, 0xC6]),
    (60.0, [0xFD, 0xFD, 0xFD]),
];

/// VIL, kg/m², after the NWS VIL colours: the reflectivity steps, from
/// grey for a trace through greens, yellows and reds to magenta and white
/// (large hail territory).
const VIL: [(f32, [u8; 3]); 15] = [
    (1.0, [0x9C, 0x9C, 0x9C]),
    (5.0, [0x04, 0xE9, 0xE7]),
    (10.0, [0x01, 0x9F, 0xF4]),
    (15.0, [0x02, 0xFD, 0x02]),
    (20.0, [0x01, 0xC5, 0x01]),
    (25.0, [0x00, 0x8E, 0x00]),
    (30.0, [0xFD, 0xF8, 0x02]),
    (35.0, [0xE5, 0xBC, 0x00]),
    (40.0, [0xFD, 0x95, 0x00]),
    (45.0, [0xFD, 0x00, 0x00]),
    (50.0, [0xD4, 0x00, 0x00]),
    (55.0, [0xBC, 0x00, 0x00]),
    (60.0, [0xF8, 0x00, 0xFD]),
    (65.0, [0x98, 0x54, 0xC6]),
    (70.0, [0xFD, 0xFD, 0xFD]),
];

/// NWS-style reflectivity steps; below 5 dBZ is transparent.
fn reflectivity(dbz: f32) -> [u8; 4] {
    const STOPS: [(f32, [u8; 3]); 15] = [
        (5.0, [0x04, 0xE9, 0xE7]),
        (10.0, [0x01, 0x9F, 0xF4]),
        (15.0, [0x03, 0x00, 0xF4]),
        (20.0, [0x02, 0xFD, 0x02]),
        (25.0, [0x01, 0xC5, 0x01]),
        (30.0, [0x00, 0x8E, 0x00]),
        (35.0, [0xFD, 0xF8, 0x02]),
        (40.0, [0xE5, 0xBC, 0x00]),
        (45.0, [0xFD, 0x95, 0x00]),
        (50.0, [0xFD, 0x00, 0x00]),
        (55.0, [0xD4, 0x00, 0x00]),
        (60.0, [0xBC, 0x00, 0x00]),
        (65.0, [0xF8, 0x00, 0xFD]),
        (70.0, [0x98, 0x54, 0xC6]),
        (75.0, [0xFD, 0xFD, 0xFD]),
    ];
    steps(&STOPS, dbz)
}

/// Diverging, m/s: green inbound (negative), red outbound (positive), grey
/// within 1 m/s of zero.
fn velocity(v: f32) -> [u8; 4] {
    let t = (v.abs() / 30.0).clamp(0.0, 1.0);
    let strong = (0x60 as f32 + t * 0x9F as f32) as u8;
    let weak = ((1.0 - t) * 0x40 as f32) as u8;
    match v {
        v if v.abs() < 1.0 => [0x77, 0x77, 0x77, 0xFF],
        v if v < 0.0 => [weak, strong, weak, 0xFF],
        _ => [strong, weak, weak, 0xFF],
    }
}

/// Spectrum width, m/s: grey (smooth flow) to orange and red (turbulence,
/// shear) over 0–20 m/s.
const SPECTRUM_WIDTH: [(f32, [u8; 3]); 6] = [
    (0.0, [0x38, 0x38, 0x38]),
    (4.0, [0x80, 0x80, 0x80]),
    (8.0, [0xC8, 0xC8, 0xC8]),
    (12.0, [0xF0, 0xB0, 0x40]),
    (16.0, [0xFF, 0x78, 0x00]),
    (20.0, [0xE8, 0x10, 0x10]),
];

/// ZDR, dB: blues below zero, light grey at zero, green → yellow → red →
/// magenta above, over −4…+8 dB.
const ZDR: [(f32, [u8; 3]); 8] = [
    (-4.0, [0x30, 0x10, 0x70]),
    (-2.0, [0x30, 0x60, 0xD0]),
    (0.0, [0xC8, 0xC8, 0xC8]),
    (1.0, [0x40, 0xC8, 0x40]),
    (2.0, [0xF0, 0xF0, 0x20]),
    (3.5, [0xFF, 0x90, 0x00]),
    (5.5, [0xE8, 0x10, 0x10]),
    (8.0, [0xFF, 0x40, 0xFF]),
];

/// KDP, °/km: grey at and below zero, then cyan → green → yellow → red →
/// magenta up to +10.
const KDP: [(f32, [u8; 3]); 8] = [
    (-2.0, [0x40, 0x40, 0x40]),
    (0.0, [0x90, 0x90, 0x90]),
    (0.5, [0x40, 0xC0, 0xF0]),
    (1.5, [0x30, 0xD0, 0x30]),
    (3.0, [0xF0, 0xF0, 0x20]),
    (5.0, [0xFF, 0x80, 0x00]),
    (7.0, [0xE8, 0x10, 0x10]),
    (10.0, [0xFF, 0x40, 0xFF]),
];

/// CC: three bands with hard edges, so non-meteorological and mixed targets
/// stand out from rain:
/// * below 0.8 (debris, birds, clutter): navy → blue → cyan;
/// * 0.8–0.97 (melting layer, hail, debris mixed with rain): yellow →
///   orange;
/// * 0.97 and up (rain and snow): red → pink.
fn correlation(cc: f32) -> [u8; 4] {
    const LOW: [(f32, [u8; 3]); 3] = [(0.2, [0x14, 0x14, 0x50]), (0.5, [0x28, 0x50, 0xC0]), (0.8, [0x40, 0xC0, 0xE8])];
    const MID: [(f32, [u8; 3]); 2] = [(0.8, [0xF0, 0xF0, 0x30]), (0.97, [0xFF, 0x8C, 0x00])];
    const HIGH: [(f32, [u8; 3]); 2] = [(0.97, [0xD0, 0x00, 0x00]), (1.05, [0xFF, 0x80, 0xC0])];
    match cc {
        v if v < 0.8 => ramp(&LOW, v),
        v if v < 0.97 => ramp(&MID, v),
        v => ramp(&HIGH, v),
    }
}

/// Linear interpolation between `stops` (ascending), clamped at the ends.
fn ramp(stops: &[(f32, [u8; 3])], v: f32) -> [u8; 4] {
    let rgb = match stops.iter().position(|&(at, _)| v < at) {
        Some(0) => stops[0].1,
        None => stops[stops.len() - 1].1,
        Some(i) => {
            let ((a, ca), (b, cb)) = (stops[i - 1], stops[i]);
            let t = (v - a) / (b - a);
            std::array::from_fn(|k| (f32::from(ca[k]) + t * (f32::from(cb[k]) - f32::from(ca[k]))).round() as u8)
        }
    };
    [rgb[0], rgb[1], rgb[2], 0xFF]
}

/// One hydrometeor class of product 165 (ICD 2620001, the table after
/// Table V's Note A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HcaClass {
    pub code: u8,
    pub short: &'static str,
    pub long: &'static str,
    pub color: [u8; 4],
}

const fn class(code: u8, short: &'static str, long: &'static str, [r, g, b]: [u8; 3]) -> HcaClass {
    HcaClass { code, short, long, color: [r, g, b, 0xFF] }
}

/// The classes, by code. RF (150) is the shared range-folded purple.
pub const HCA_CLASSES: [HcaClass; 15] = [
    class(10, "BI", "Biological", [0x9C, 0x9C, 0x9C]),
    class(20, "GC", "Ground clutter / AP", [0x6A, 0x5A, 0x4A]),
    class(30, "IC", "Ice crystals", [0xFF, 0xA8, 0xE8]),
    class(40, "DS", "Dry snow", [0x90, 0xD0, 0xFF]),
    class(50, "WS", "Wet snow", [0x20, 0x60, 0xFF]),
    class(60, "RA", "Light / moderate rain", [0x70, 0xF0, 0x70]),
    class(70, "HR", "Heavy rain", [0x00, 0x9A, 0x00]),
    class(80, "BD", "Big drops", [0xFF, 0xF0, 0x00]),
    class(90, "GR", "Graupel", [0xC0, 0x70, 0xE0]),
    class(100, "HA", "Hail, possibly with rain", [0xFF, 0x20, 0x20]),
    class(110, "LH", "Large hail", [0xB0, 0x00, 0x00]),
    class(120, "GH", "Giant hail", [0x60, 0x00, 0x00]),
    class(140, "UK", "Unknown", [0xE8, 0xE8, 0xE8]),
    class(150, "RF", "Range folded", [RANGE_FOLDED[0], RANGE_FOLDED[1], RANGE_FOLDED[2]]),
    // Not listed by the ICD, but sent by some builds for "no echo".
    class(0, "ND", "Below threshold", [0, 0, 0]),
];

/// The class with `code`, except ND (0), which is transparent.
pub fn hca_class(code: u8) -> Option<&'static HcaClass> {
    HCA_CLASSES.iter().find(|c| c.code == code && c.code != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramps_interpolate_and_clamp() {
        assert_eq!(ramp(&ZDR, -10.0), [0x30, 0x10, 0x70, 0xFF]);
        assert_eq!(ramp(&ZDR, 0.0), [0xC8, 0xC8, 0xC8, 0xFF], "neutral at 0 dB");
        assert_eq!(ramp(&ZDR, 0.5), [0x84, 0xC8, 0x84, 0xFF]);
        assert_eq!(ramp(&ZDR, 99.0), [0xFF, 0x40, 0xFF, 0xFF]);
    }

    #[test]
    fn correlation_bands_have_hard_edges() {
        let below = correlation(0.799);
        let inside = correlation(0.8);
        let top = correlation(0.969);
        let rain = correlation(0.97);
        assert_ne!(below, inside);
        assert_eq!(inside, [0xF0, 0xF0, 0x30, 0xFF]);
        assert_ne!(top, rain);
        assert_eq!(rain, [0xD0, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn echo_tops_and_vil_step() {
        assert_eq!(value_color(ProductFamily::EchoTops, 0.0), [0x76, 0x76, 0x76, 0xFF], "0 kft is drawn");
        assert_eq!(value_color(ProductFamily::EchoTops, 34.0), [0xE0, 0xB0, 0x00, 0xFF]);
        assert_eq!(value_color(ProductFamily::EchoTops, 70.0), [0xFD, 0xFD, 0xFD, 0xFF]);
        assert_eq!(value_color(ProductFamily::Vil, 0.5), TRANSPARENT);
        assert_eq!(value_color(ProductFamily::Vil, 1.0), [0x9C, 0x9C, 0x9C, 0xFF]);
        assert_eq!(value_color(ProductFamily::Vil, 45.0), [0xFD, 0x00, 0x00, 0xFF]);
        assert_eq!(
            value_color(ProductFamily::CompositeReflectivity, 30.0),
            value_color(ProductFamily::Reflectivity, 30.0),
            "the composites use the reflectivity colours"
        );
    }

    #[test]
    fn hca_codes() {
        assert_eq!(hca_class(60).unwrap().short, "RA");
        assert_eq!(hca_class(150).unwrap().color, RANGE_FOLDED);
        assert_eq!(hca_class(0), None);
        assert_eq!(hca_class(130), None);
    }
}
