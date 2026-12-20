//! `radar.wgsl`'s smoothing, on synthetic grids and sweeps whose blends are
//! known, and on real HCA.
//!
//! Needs a GPU adapter, as `render_test` does.

use std::path::Path;

use darxen_core::radar::{
    self, ProductFamily, RadarRaster, SweepGeometry, ValueScale,
    palette::{RANGE_FOLDED, code_palette, palette, value_color},
};
use darxen_render::{DEFAULT_BACKGROUND, FrameOptions, Renderer};

const SIZE: u32 = 600;

/// N0B's scale: level `2 + 2 × (dBZ + 32)`.
fn dbz(v: f32) -> u8 {
    (2.0 + 2.0 * (v + 32.0)) as u8
}

fn pixel(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    rgba[i..i + 4].try_into().unwrap()
}

/// A 2 × 2 grid of 100 km cells (3 px per km in a 600 px frame: the cells'
/// centres at 150 and 450 px), `levels` in row order.
fn grid(levels: [u8; 4]) -> RadarRaster {
    let mut raster = RadarRaster::mock();
    raster.geometry = SweepGeometry::Grid { cols: 2, rows: 2, cell_km: 100.0 };
    raster.max_range_km = 100.0;
    raster.levels = levels.to_vec();
    raster
}

/// `raster` on `scale`, with the family's palettes.
fn rescale(mut raster: RadarRaster, family: ProductFamily, scale: ValueScale) -> RadarRaster {
    raster.metadata.value_scale = scale;
    raster.palette_rgba = palette(family, &scale);
    raster.code_palette_rgba = code_palette(family, &scale);
    raster.smoothable = scale.smoothing_codes().is_some();
    raster
}

fn render(renderer: &Renderer, raster: &RadarRaster, smooth: bool) -> Vec<u8> {
    renderer.render_rgba(raster, &[], &FrameOptions::new(SIZE, SIZE).with_smooth(smooth)).unwrap()
}

#[test]
fn halfway_between_10_and_50_dbz_is_30() {
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let (ten, fifty) = (dbz(10.0), dbz(50.0));
    let raster = grid([ten, fifty, ten, fifty]);
    let rgba = render(&renderer, &raster, true);
    // Each texel's own colour at its centre, 30 dBZ's halfway between.
    assert_eq!(pixel(&rgba, 150, 150), raster.color(ten));
    assert_eq!(pixel(&rgba, 450, 450), raster.color(fifty));
    assert_eq!(pixel(&rgba, 300, 150), value_color(ProductFamily::Reflectivity, 30.0));
    // Monotonic across: every colour on the way is one of the steps from
    // 10 to 50 dBZ, in order.
    let steps: Vec<[u8; 4]> =
        (10..=50).step_by(5).map(|v| value_color(ProductFamily::Reflectivity, v as f32)).collect();
    let mut last = 0;
    for x in 150..450 {
        let i = steps.iter().position(|&c| c == pixel(&rgba, x, 300)).unwrap_or_else(|| panic!("x {x}"));
        assert!(i >= last, "x {x}: {i} after {last}");
        last = i;
    }
    assert_eq!(last, steps.len() - 1);
    // Unsmoothed, the halfway line is a hard edge.
    let crisp = render(&renderer, &raster, false);
    assert_eq!(pixel(&crisp, 298, 150), raster.color(ten));
    assert_eq!(pixel(&crisp, 302, 150), raster.color(fifty));
}

#[test]
fn an_echo_ends_halfway_to_an_empty_texel() {
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let fifty = dbz(50.0);
    let raster = grid([fifty, 0, fifty, 0]);
    let rgba = render(&renderer, &raster, true);
    for y in [20, 150, 300, 450, 580] {
        assert_eq!(pixel(&rgba, 5, y), raster.color(fifty), "the grid's west edge");
        assert_eq!(pixel(&rgba, 296, y), raster.color(fifty), "y {y}");
        assert_eq!(pixel(&rgba, 304, y), DEFAULT_BACKGROUND, "y {y}");
    }
}

#[test]
fn range_folding_draws_whole() {
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let velocity = ValueScale::Linear { min: -63.5, step: 0.5, level_one_folded: true };
    let outbound = 2 + 2 * (63 + 20); // +20 m/s
    let raster = rescale(grid([1, outbound, 1, outbound]), ProductFamily::Velocity, velocity);
    let rgba = render(&renderer, &raster, true);
    let red = raster.color(outbound);
    for x in (0..SIZE).step_by(3) {
        let expected = if x < 300 { RANGE_FOLDED } else { red };
        assert_eq!(pixel(&rgba, x, 150), expected, "x {x}: a flag isn't blended, nor blends");
    }
}

/// `n` radials of 4 bins, `level(row)` in every bin.
fn sweep(n: u32, level: impl Fn(u32) -> u8) -> RadarRaster {
    let mut raster = RadarRaster::mock();
    raster.geometry = SweepGeometry::Polar { num_radials: n, num_bins: 4, first_bin_km: 0.0, bin_size_km: 25.0 };
    raster.max_range_km = 100.0;
    raster.levels = (0..n).flat_map(|row| [level(row); 4]).collect();
    raster
}

/// The pixel at `azimuth_deg`, 60 km out.
fn at_azimuth(rgba: &[u8], azimuth_deg: f32) -> [u8; 4] {
    let (s, c) = azimuth_deg.to_radians().sin_cos();
    pixel(rgba, (300.0 + 180.0 * s) as u32, (300.0 - 180.0 * c) as u32)
}

#[test]
fn bands_cross_azimuth_rows_and_north_without_a_step() {
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    // 8 radials of 45°: 10 dBZ east of north to south, 50 dBZ the rest.
    let (ten, fifty) = (dbz(10.0), dbz(50.0));
    let raster = sweep(8, |row| if row < 4 { ten } else { fifty });
    let rgba = render(&renderer, &raster, true);
    let crisp = render(&renderer, &raster, false);
    // Smoothed, the colours between the rows' centres blend; unsmoothed
    // they step at the rows' edge.
    let blends = |rgba: &[u8], from: f32| {
        (0..=90).filter(|i| {
            let c = at_azimuth(rgba, from + *i as f32 * 0.5);
            c != raster.color(ten) && c != raster.color(fifty)
        })
        .count()
    };
    assert!(blends(&rgba, 157.5) > 20, "south: {}", blends(&rgba, 157.5));
    assert_eq!(blends(&crisp, 157.5), 0);
    // North, between the last row and row 0, blends just as south does:
    // the same distance from row 0's centre as from row 3's.
    assert!(blends(&rgba, -22.5) > 20, "north: {}", blends(&rgba, -22.5));
    for d in [2.0, 8.0, 15.0, 20.0] {
        assert_eq!(at_azimuth(&rgba, d), at_azimuth(&rgba, 180.0 - d), "{d}° east of north");
        assert_eq!(at_azimuth(&rgba, -d), at_azimuth(&rgba, 180.0 + d), "{d}° west of north");
    }
}

#[test]
fn hca_draws_the_same_smoothed_or_not() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/samples/hca-165-sample.sn");
    let raster = RadarRaster::from_product(&radar::parse(&std::fs::read(path).unwrap()).unwrap()).unwrap();
    assert!(!raster.smoothable);
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    assert_eq!(render(&renderer, &raster, true), render(&renderer, &raster, false));
}

#[test]
fn smoothing_changes_a_real_sweep_only_at_edges() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/fixtures/p94r0-sample.sn");
    let raster = RadarRaster::from_product(&radar::parse(&std::fs::read(path).unwrap()).unwrap()).unwrap();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let (smooth, crisp) = (render(&renderer, &raster, true), render(&renderer, &raster, false));
    let changed = smooth.chunks(4).zip(crisp.chunks(4)).filter(|(a, b)| a != b).count();
    let echo = crisp.chunks(4).filter(|p| *p != DEFAULT_BACKGROUND).count();
    assert!(changed > 0 && changed < echo, "{changed} of {echo} echo pixels changed");
}
