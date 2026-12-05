//! Reusing a `PreparedSweep` and `PreparedSite` across frames must give the
//! same bytes as rendering every frame from scratch.
//!
//! Needs a GPU adapter, like `render_test.rs`.

use std::path::{Path, PathBuf};

use darxen_core::{
    overlay::{MapExtent, ParsedLayer},
    radar::{self, RadarRaster},
    storms::Point,
};
use darxen_render::{
    Dash, FrameOptions, LineStyle, MapDetail, Overlay, PreparedSite, RenderError, Renderer, View,
    MAX_CACHED_DASH_OCTAVES,
};

/// One map for every view these tests use: the whole hemisphere, full detail.
const WHOLE_MAP: MapDetail = MapDetail { extent: MapExtent::Hemisphere, tolerance_km: 0.0 };

/// Renders `raster` from scratch on `renderer`, with the map at `detail`.
fn fresh_render(
    renderer: &Renderer,
    raster: &RadarRaster,
    overlays: &[Overlay<'_>],
    detail: MapDetail,
    options: &FrameOptions,
) -> Vec<u8> {
    let sweep = renderer.prepare_sweep(raster);
    let site: PreparedSite = renderer.prepare_site(raster.site_lat, raster.site_lon, detail, overlays).unwrap();
    renderer.render_prepared_rgba(&sweep, Some(&site), options).unwrap()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/fixtures").join(name)
}

fn raster(name: &str) -> RadarRaster {
    RadarRaster::from_product(&radar::parse(&std::fs::read(fixture(name)).unwrap()).unwrap()).unwrap()
}

fn layer(name: &str) -> ParsedLayer {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/assets/shapefiles").join(name);
    ParsedLayer::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// Dashed counties under solid states, as in the app.
struct Map {
    counties: ParsedLayer,
    states: ParsedLayer,
}

impl Map {
    fn load() -> Self {
        Map { counties: layer("counties.shp"), states: layer("states.shp") }
    }

    fn overlays(&self) -> [Overlay<'_>; 2] {
        [
            Overlay {
                layer: &self.counties,
                style: LineStyle {
                    color: [0xB3, 0xB3, 0xB3, 0x99],
                    width_px: 0.75,
                    dash: Some(Dash { on_px: 4.0, off_px: 3.0 }),
                    casing: None,
                },
            },
            Overlay {
                layer: &self.states,
                style: LineStyle { color: [0xFF, 0xFF, 0xFF, 0xE6], width_px: 1.5, dash: None, casing: None },
            },
        ]
    }
}

fn frame(width: u32, height: u32, zoom: f32, [x_km, y_km]: [f32; 2]) -> FrameOptions {
    FrameOptions::new(width, height).with_view(View { zoom, center: Point { x_km, y_km } })
}

#[test]
fn prepared_frames_match_fresh_renders_across_views_and_sizes() {
    let raster = raster("p94r0-sample.sn");
    let map = Map::load();
    let overlays = map.overlays();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let fresh = Renderer::new().unwrap();

    let sweep = renderer.prepare_sweep(&raster);
    let site = renderer.prepare_site(raster.site_lat, raster.site_lon, WHOLE_MAP, &overlays).unwrap();
    assert_eq!(site.layer_count(), 2);

    // (frame, dash builds so far): pans and zooms within an octave reuse the
    // dashes; a new octave or a new base scale (frame size) re-dashes.
    let frames = [
        (frame(600, 600, 1.0, [0.0, 0.0]), 1),
        (frame(600, 600, 1.0, [40.0, -30.0]), 1), // pan
        (frame(600, 600, 1.5, [-10.0, 20.0]), 1), // zoom within octave 0
        (frame(600, 600, 6.0, [-10.0, 20.0]), 2), // octave 2
        (frame(600, 600, 7.9, [-30.0, 5.0]), 2),
        (frame(320, 240, 1.0, [0.0, 0.0]), 3), // new size, same octave: new base scale
        (frame(800, 600, 3.0, [170.0, -200.0]), 4),
        (frame(800, 600, 3.0, [150.0, -180.0]), 4),
        (frame(600, 600, 1.0, [0.0, 0.0]), 5), // evicted since by the other sizes
        (frame(600, 600, 0.5, [0.0, 0.0]), 6),
        (frame(600, 600, 1.2, [10.0, 10.0]), 6), // octave 0 at 600×600 still cached
    ];
    let bare = fresh.render_rgba(&raster, &[], &frames[0].0).unwrap();
    for (i, (options, builds)) in frames.iter().enumerate() {
        let reused = renderer.render_prepared_rgba(&sweep, Some(&site), options).unwrap();
        let expected = fresh_render(&fresh, &raster, &overlays, WHOLE_MAP, options);
        assert_eq!(reused.len(), (options.width * options.height * 4) as usize);
        let differing = reused.iter().zip(&expected).filter(|(a, b)| a != b).count();
        assert_eq!(differing, 0, "frame {i} {options:?}: {differing} bytes differ from a fresh render");
        assert_eq!(site.dash_builds(), *builds, "frame {i} {options:?}");
        assert!(site.cached_dash_octaves().len() <= MAX_CACHED_DASH_OCTAVES);
        if i == 0 {
            assert_ne!(reused, bare, "the map should be drawn");
        }
    }
}

#[test]
fn dash_octaves_are_cached_least_recently_used_first() {
    let raster = RadarRaster::mock();
    let map = Map::load();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let sweep = renderer.prepare_sweep(&raster);
    let site = renderer.prepare_site(raster.site_lat, raster.site_lon, WHOLE_MAP, &map.overlays()).unwrap();

    let at = |zoom| {
        renderer.render_prepared_rgba(&sweep, Some(&site), &frame(200, 200, zoom, [0.0, 0.0])).unwrap();
        (site.cached_dash_octaves(), site.dash_builds())
    };
    assert_eq!(at(1.0), (vec![0], 1));
    assert_eq!(at(2.0), (vec![0, 1], 2));
    assert_eq!(at(1.9), (vec![1, 0], 2), "back across the boundary: no re-dash");
    assert_eq!(at(4.0), (vec![0, 2], 3), "octave 1 evicted");
    assert_eq!(at(2.5), (vec![2, 1], 4));
}

#[test]
fn sweeps_from_one_radar_share_a_prepared_site() {
    let p94 = raster("p94r0-sample.sn");
    let mock = RadarRaster::mock(); // also KTBW, 460 km
    let tdwr = raster("tdwr-base-48nmi-sample.last"); // TPA, a different site
    let map = Map::load();
    let overlays = map.overlays();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let fresh = Renderer::new().unwrap();

    let site = renderer.prepare_site(p94.site_lat, p94.site_lon, WHOLE_MAP, &overlays).unwrap();
    let sweeps = [renderer.prepare_sweep(&p94), renderer.prepare_sweep(&mock)];
    assert!(sweeps.iter().all(|s| site.matches(s)));
    // A product with another range from the same radar shares the map too.
    let mut short = p94.clone();
    short.max_range_km = 230.0;
    assert!(site.matches(&renderer.prepare_sweep(&short)), "range does not matter");

    // Scrub the two-frame loop back and forth at two views.
    let mut frames = Vec::new();
    for options in [frame(500, 400, 2.0, [-20.0, 10.0]), frame(500, 400, 2.0, [25.0, -15.0])] {
        for (sweep, raster) in sweeps.iter().zip([&p94, &mock]).chain(sweeps.iter().zip([&p94, &mock])) {
            let reused = renderer.render_prepared_rgba(sweep, Some(&site), &options).unwrap();
            let expected = fresh_render(&fresh, raster, &overlays, WHOLE_MAP, &options);
            assert!(reused == expected, "{} at {options:?} differs from a fresh render", raster.site_id);
            frames.push(reused);
        }
    }
    assert_ne!(frames[0], frames[1], "the two sweeps should differ");
    assert_eq!(frames[0], frames[2], "the same sweep and view should repeat exactly");
    assert_eq!(site.dash_builds(), 1, "one zoom and size: dashed once for every sweep");

    // A sweep from another radar does not fit this site's map.
    let other = renderer.prepare_sweep(&tdwr);
    assert!(!site.matches(&other));
    let err = renderer.render_prepared_rgba(&other, Some(&site), &frame(100, 100, 1.0, [0.0, 0.0]));
    assert!(matches!(err, Err(RenderError::SiteMismatch { .. })), "{err:?}");
    // ...but renders without one.
    assert!(renderer.render_prepared_rgba(&other, None, &frame(100, 100, 1.0, [0.0, 0.0])).is_ok());

    // Prepared resources are tied to their renderer.
    let err = fresh.render_prepared_rgba(&sweeps[0], None, &frame(100, 100, 1.0, [0.0, 0.0]));
    assert!(matches!(err, Err(RenderError::ForeignResource)), "{err:?}");
}

#[test]
fn invalid_dash_lengths_are_rejected() {
    let map = Map::load();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let raster = RadarRaster::mock();
    let bad = Overlay {
        layer: &map.states,
        style: LineStyle {
            color: [0xFF; 4],
            width_px: 1.0,
            dash: Some(Dash { on_px: 4.0, off_px: 0.0 }),
            casing: None,
        },
    };
    let err = renderer.prepare_site(raster.site_lat, raster.site_lon, WHOLE_MAP, &[bad]);
    assert!(matches!(err, Err(RenderError::InvalidStyle(_))));
}
