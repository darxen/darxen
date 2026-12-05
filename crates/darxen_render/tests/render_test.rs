//! Headless GPU rendering of the KTBW P94 sample, checked pixel by pixel
//! against the CPU-side raster and projected map geometry.
//!
//! Needs a GPU adapter (Vulkan, Metal, DX12 or GL; a software adapter such as
//! lavapipe works too).

use std::path::Path;

use darxen_core::{
    overlay::{ParsedLayer, RadarProjection},
    radar::{self, Level3Product, RadarRaster, SweepGeometry},
    storms::Point,
};
use darxen_render::{
    render_frame_png, Dash, FrameOptions, Geometry, LineStyle, MapDetail, Overlay, PxPoint, Renderer, View,
    DEFAULT_BACKGROUND,
};

const SIZE: u32 = 600;

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/fixtures").join(name)
}

fn p94() -> Level3Product {
    radar::parse(&std::fs::read(fixture("p94r0-sample.sn")).unwrap()).unwrap()
}

fn states() -> ParsedLayer {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/assets/shapefiles/states.shp");
    ParsedLayer::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    rgba[i..i + 4].try_into().unwrap()
}

/// What `radar.wgsl` should produce at pixel centre (x + ½, y + ½), computed
/// on the CPU in f64.
fn expected_radar_pixel(raster: &RadarRaster, g: &Geometry, x: u32, y: u32) -> [u8; 4] {
    let dx = f64::from(x) + 0.5 - f64::from(g.origin.x_px);
    let dy = f64::from(y) + 0.5 - f64::from(g.origin.y_px);
    let range_km = dx.hypot(dy) / f64::from(g.px_per_km);
    let max = f64::from(raster.max_range_km);
    if range_km >= max {
        return DEFAULT_BACKGROUND;
    }
    let theta = dx.atan2(-dy).rem_euclid(std::f64::consts::TAU);
    let SweepGeometry::Polar { num_radials, num_bins, .. } = raster.geometry else { panic!("a polar sweep") };
    let (rows, bins) = (num_radials as usize, num_bins as usize);
    let row = ((theta / std::f64::consts::TAU * rows as f64) as usize).min(rows - 1);
    let bin = ((range_km / max * bins as f64) as usize).min(bins - 1);
    let color = raster.color(raster.level(row, bin));
    // Palette alpha is 0 or 255, so straight-alpha blending is exact.
    if color[3] == 0xFF { color } else { DEFAULT_BACKGROUND }
}

#[test]
fn radar_pixels_match_the_raster_at_several_views() {
    let raster = RadarRaster::from_product(&p94()).unwrap();
    assert!(raster.palette_rgba.chunks(4).all(|c| c[3] == 0 || c[3] == 0xFF));
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");

    for view in [
        View::default(),
        View { zoom: 6.0, center: Point { x_km: -10.0, y_km: 20.0 } },
        View { zoom: 3.0, center: Point { x_km: 170.0, y_km: -200.0 } }, // storms SE, range edge in view
        View { zoom: 0.5, center: Point::default() },     // zoomed out: lots of background
    ] {
        let rgba = renderer
            .render_rgba(&raster, &[], &FrameOptions::new(SIZE, SIZE).with_view(view))
            .unwrap();
        assert_eq!(rgba.len(), (SIZE * SIZE * 4) as usize);
        let g = view.geometry(SIZE, SIZE, raster.max_range_km);

        let (mut checked, mut echoes, mut mismatched) = (0, 0, 0);
        for y in (0..SIZE).step_by(2) {
            for x in (0..SIZE).step_by(2) {
                let expected = expected_radar_pixel(&raster, &g, x, y);
                checked += 1;
                if expected != DEFAULT_BACKGROUND {
                    echoes += 1;
                }
                if pixel(&rgba, SIZE, x, y) != expected {
                    mismatched += 1;
                }
            }
        }
        // f32 vs f64 rounding can flip a pixel that sits exactly on a bin or
        // radial boundary; anything systematic would be far above this.
        assert!(
            mismatched * 1000 <= checked,
            "{view:?}: {mismatched} of {checked} pixels differ from the raster"
        );
        assert!(echoes > 500, "{view:?}: only {echoes} echo pixels; view misses the storms?");
    }
}

#[test]
fn a_grid_draws_its_cells_where_they_lie() {
    // A 4 × 4 grid of 50 km cells: only the north-east corner cell (row 0,
    // column 3) has data, the mock's purple ring level.
    let mut raster = RadarRaster::mock();
    raster.geometry = SweepGeometry::Grid { cols: 4, rows: 4, cell_km: 50.0 };
    raster.max_range_km = 100.0;
    raster.levels = vec![0; 16];
    raster.levels[3] = RadarRaster::MOCK_RING_LEVEL;
    let purple = raster.color(RadarRaster::MOCK_RING_LEVEL);
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");

    // 3 px per km: the radar at (300, 300), the cell 450–600 × 0–150.
    let rgba = renderer.render_rgba(&raster, &[], &FrameOptions::new(SIZE, SIZE)).unwrap();
    for y in (0..SIZE).step_by(5) {
        for x in (0..SIZE).step_by(5) {
            let inside = (452..598).contains(&x) && (2..148).contains(&y);
            let outside = !(448..=600).contains(&x) || y > 152;
            let p = pixel(&rgba, SIZE, x, y);
            if inside {
                assert_eq!(p, purple, "({x}, {y}) is in the north-east cell");
            } else if outside {
                assert_eq!(p, DEFAULT_BACKGROUND, "({x}, {y})");
            }
        }
    }

    // Zoomed out, nothing is drawn beyond the grid: the cell's corner is at
    // (+100, +100) km, so the frame's north-east corner stays empty.
    let view = View { zoom: 0.5, center: Point::default() };
    let rgba = renderer.render_rgba(&raster, &[], &FrameOptions::new(SIZE, SIZE).with_view(view)).unwrap();
    let g = view.geometry(SIZE, SIZE, raster.max_range_km);
    let PxPoint { x_px: cx, y_px: cy } = g.km_to_px(Point { x_km: 75.0, y_km: 75.0 });
    assert_eq!(pixel(&rgba, SIZE, cx as u32, cy as u32), purple);
    let PxPoint { x_px: ex, y_px: ey } = g.km_to_px(Point { x_km: 110.0, y_km: 110.0 });
    assert_eq!(pixel(&rgba, SIZE, ex as u32, ey as u32), DEFAULT_BACKGROUND, "past the grid");
    let purple_pixels = rgba.chunks(4).filter(|p| *p == purple).count();
    let side = 50.0 * g.px_per_km;
    assert!((purple_pixels as f32 - side * side).abs() < 4.0 * side, "{purple_pixels} px");
}

#[test]
fn state_lines_are_drawn_where_projected_and_nowhere_else() {
    let raster = RadarRaster::from_product(&p94()).unwrap();
    let layer = states();
    let style = LineStyle { color: [0xFF, 0xFF, 0xFF, 0xFF], width_px: 2.0, dash: None, casing: None };
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let options = FrameOptions::new(SIZE, SIZE);

    let bare = renderer.render_rgba(&raster, &[], &options).unwrap();
    let mapped = renderer.render_rgba(&raster, &[Overlay { layer: &layer, style }], &options).unwrap();

    // The same segments the renderer projected, in pixels.
    let g = options.view.geometry(SIZE, SIZE, raster.max_range_km);
    let detail = MapDetail::for_view(&options.view, SIZE, SIZE, raster.max_range_km);
    // 0.65 px/km: the 0.5 km level, a third of a pixel at most.
    assert_eq!(detail.tolerance_km, 0.5);
    let projection = RadarProjection::new(raster.site_lat, raster.site_lon, detail.extent).unwrap();
    let segments: Vec<[f32; 4]> = layer
        .project_lod(&projection, &[detail.tolerance_km])
        .remove(0)
        .coords
        .as_chunks::<4>()
        .0
        .iter()
        .map(|s| {
            let PxPoint { x_px: ax, y_px: ay } = g.km_to_px(Point { x_km: s[0], y_km: s[1] });
            let PxPoint { x_px: bx, y_px: by } = g.km_to_px(Point { x_km: s[2], y_km: s[3] });
            [ax, ay, bx, by]
        })
        .collect();
    assert!(segments.len() > 500);
    let distance_to_lines = |px: f32, py: f32| {
        segments
            .iter()
            .map(|&[ax, ay, bx, by]| {
                let (dx, dy) = (bx - ax, by - ay);
                let len2 = dx * dx + dy * dy;
                let t = if len2 > 0.0 { (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                (px - ax - t * dx).hypot(py - ay - t * dy)
            })
            .fold(f32::INFINITY, f32::min)
    };

    let (mut changed, mut solid) = (0, 0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (before, after) = (pixel(&bare, SIZE, x, y), pixel(&mapped, SIZE, x, y));
            if before == after {
                continue;
            }
            changed += 1;
            let d = distance_to_lines(x as f32 + 0.5, y as f32 + 0.5);
            // Half the stroke, the square cap, and one pixel of MSAA coverage.
            assert!(d <= 1.0 + 1.0 + 1.5, "pixel ({x}, {y}) changed {d:.2} px from any state line");
            if after[..3].iter().all(|&c| c >= 0xF0) {
                solid += 1;
            }
        }
    }
    assert!(changed > 2000, "only {changed} pixels drawn");
    assert!(solid > changed / 4, "lines should be mostly opaque white: {solid} of {changed}");

    // Some line pixels near the Gulf coast just west of the radar: the
    // coastline passes within 60 km of KTBW.
    let near_coast = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| (x, y))).any(|(x, y)| {
        let Point { x_km: kx, y_km: ky } = g.px_to_km(PxPoint { x_px: x as f32 + 0.5, y_px: y as f32 + 0.5 });
        kx < 0.0 && kx.hypot(ky) < 60.0 && pixel(&mapped, SIZE, x, y) != pixel(&bare, SIZE, x, y)
    });
    assert!(near_coast, "expected the Gulf coastline west of KTBW");
}

#[test]
fn dashed_lines_cover_part_of_a_solid_stroke() {
    let raster = RadarRaster::from_product(&p94()).unwrap();
    let layer = states();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let options = FrameOptions::new(SIZE, SIZE);
    let lit = |dash| {
        let style = LineStyle { color: [0xFF, 0, 0, 0xFF], width_px: 2.0, dash, casing: None };
        let rgba = renderer.render_rgba(&raster, &[Overlay { layer: &layer, style }], &options).unwrap();
        rgba.chunks(4).filter(|p| p[0] > 0xC0 && p[1] < 0x40 && p[2] < 0x40).count()
    };
    let (solid, dashed) = (lit(None), lit(Some(Dash { on_px: 4.0, off_px: 4.0 })));
    let ratio = dashed as f64 / solid as f64;
    assert!((0.3..0.7).contains(&ratio), "4-on/4-off should light about half: {dashed}/{solid}");
}

#[test]
fn one_shot_png_helper_round_trips() {
    let product = p94();
    let layer = states();
    let style = LineStyle { color: [0xFF, 0xFF, 0xFF, 0xE6], width_px: 1.5, dash: None, casing: None };
    let png = render_frame_png(320, 240, &product, &[Overlay { layer: &layer, style }], &View::default()).unwrap();

    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height, info.color_type), (320, 240, png::ColorType::Rgba));
    assert_eq!(&buf[..4], &DEFAULT_BACKGROUND, "corner is outside the range circle");
}

#[test]
fn invalid_sizes_are_rejected() {
    let raster = RadarRaster::mock();
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    assert!(renderer.render_rgba(&raster, &[], &FrameOptions::new(0, 10)).is_err());
    assert!(renderer.render_rgba(&raster, &[], &FrameOptions::new(10, 1 << 20)).is_err());
}

#[test]
fn zoomed_out_renders_draw_the_map_past_the_range_circle() {
    let raster = RadarRaster::from_product(&p94()).unwrap();
    let layer = states();
    let style = LineStyle { color: [0xFF, 0xFF, 0xFF, 0xFF], width_px: 1.0, dash: None, casing: None };
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let options = FrameOptions::new(SIZE, SIZE).with_view(View { zoom: 0.2, center: Point::default() });

    let detail = MapDetail::for_view(&options.view, SIZE, SIZE, raster.max_range_km);
    assert!(detail.extent.radius_km() > 3000.0, "{detail:?}");
    assert!(detail.tolerance_km > 0.0, "simplified at 0.13 px/km: {detail:?}");

    let bare = renderer.render_rgba(&raster, &[], &options).unwrap();
    let mapped = renderer.render_rgba(&raster, &[Overlay { layer: &layer, style }], &options).unwrap();
    let g = options.view.geometry(SIZE, SIZE, raster.max_range_km);
    let beyond = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let Point { x_km: kx, y_km: ky } = g.px_to_km(PxPoint { x_px: x as f32 + 0.5, y_px: y as f32 + 0.5 });
            kx.hypot(ky) > 600.0 && pixel(&mapped, SIZE, x, y) != pixel(&bare, SIZE, x, y)
        })
        .count();
    assert!(beyond > 1000, "state lines well past 460 km: {beyond} pixels");
}

#[test]
fn map_detail_follows_the_view() {
    let at = |zoom, width, height| {
        MapDetail::for_view(&View { zoom, center: Point::default() }, width, height, 460.0)
    };
    let full = at(1.0, 1024, 1024);
    assert_eq!(full.tolerance_km, 0.25, "1.11 px/km: a quarter km is 0.28 px");
    assert_eq!(at(2.0, 1024, 1024).tolerance_km, 0.0, "2.2 px/km: full detail");
    // Square frame at zoom 1: the corners are 460 √2 km out, plus 5 %.
    let darxen_core::overlay::MapExtent::Range(r) = full.extent else { panic!("{full:?}") };
    assert!((r - 460.0 * 2f64.sqrt() * 1.05).abs() < 0.5, "{r}");
    assert_eq!(at(0.2, 1024, 1024).tolerance_km, 2.0); // 0.22 px/km
    assert_eq!(at(0.02, 1024, 1024).tolerance_km, 16.0);
    assert_eq!(at(0.02, 1024, 1024).extent, darxen_core::overlay::MapExtent::Hemisphere);
}


/// A one-line `.shp` along the radar's latitude, 2° either side of it, with
/// a vertex every 0.01° (a parallel curves on the projection).
fn line_through_the_radar(raster: &RadarRaster) -> ParsedLayer {
    let (lat, lon) = (raster.site_lat, raster.site_lon);
    let line = shapefile::Polyline::new((-200..=200).map(|i| shapefile::Point::new(lon + f64::from(i) / 100.0, lat)).collect());
    let mut shp = std::io::Cursor::new(Vec::new());
    {
        let mut writer = shapefile::ShapeWriter::new(&mut shp);
        writer.write_shape(&line).unwrap();
        writer.finalize().unwrap();
    }
    ParsedLayer::parse_bytes(shp.get_ref()).unwrap()
}

#[test]
fn a_cased_interstate_stays_visible_over_a_yellow_core() {
    // A 4 × 4 grid of 50 km cells, all the reflectivity palette's yellow
    // (#E5BC00), the radar colour closest to the interstates' muted yellow.
    let mut raster = RadarRaster::mock();
    raster.geometry = SweepGeometry::Grid { cols: 4, rows: 4, cell_km: 50.0 };
    raster.max_range_km = 100.0;
    let yellow = [0xE5, 0xBC, 0x00, 0xFF];
    let core = (0..=255u8).find(|&l| raster.color(l) == yellow).expect("the palette has #E5BC00");
    raster.levels = vec![core; 16];

    let highways = darxen_render::STANDARD_LAYERS.into_iter().find(|l| l.name == "highways.shp").unwrap().style;
    let casing = highways.casing.expect("interstates have a casing");
    let ([cr, cg, cb, ca], casing_px) = (casing.color, casing.width_px);
    let layer = line_through_the_radar(&raster);
    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    // 3 px per km. Centred 1/6 km north of the radar, the line (along the
    // radar's latitude) falls half a pixel down, on pixel row 300's centre.
    let center = Point { x_km: 0.0, y_km: 0.5 / 3.0 };
    let options = FrameOptions::new(SIZE, SIZE).with_view(View { zoom: 1.0, center });
    let rgba = renderer.render_rgba(&raster, &[Overlay { layer: &layer, style: highways }], &options).unwrap();

    let (x, y) = (SIZE / 2 + 6, SIZE / 2); // 2 km east of the radar
    assert_eq!(pixel(&rgba, SIZE, x, y - 10), yellow, "away from the line: the core");
    // Straight-alpha "over", channel by channel.
    let over = |top: [u8; 4], under: [u8; 3]| -> [u8; 3] {
        let a = f32::from(top[3]) / 255.0;
        std::array::from_fn(|i| (f32::from(top[i]) * a + f32::from(under[i]) * (1.0 - a)).round() as u8)
    };
    let cased = over([cr, cg, cb, ca], [0xE5, 0xBC, 0]);
    let road = over(highways.color, cased);
    let close = |p: [u8; 4], want: [u8; 3], what: &str| {
        assert!(
            p[..3].iter().zip(want).all(|(&a, b)| a.abs_diff(b) <= 24),
            "{what}: {p:?}, expected about {want:?}"
        );
    };
    close(pixel(&rgba, SIZE, x, y), road, "the line's centre is the road colour");
    // One pixel either side: past the 1.25 px line, within its 1 px casing.
    assert!(casing_px >= 1.0);
    let brightness = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
    for edge in [y - 1, y + 1] {
        // Darker than one `cased` blend where the translucent casing
        // overlaps itself at the polyline's joints, so only compare.
        let p = pixel(&rgba, SIZE, x, edge);
        let b = brightness([p[0], p[1], p[2]]);
        assert!(b < brightness(road) && b < brightness([0xE5, 0xBC, 0]), "row {edge} is darker than both: {p:?}");
    }
}

#[test]
fn a_tornado_warning_draws_while_in_effect() {
    use darxen_core::{
        overlay::MapExtent,
        warnings::{WARNING_CASING, WarningTimeline, parse_nws_alerts},
    };
    use darxen_render::FrameLines;

    let json = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../darxen_core/tests/fixtures/warnings/nws_tor_ktae_20261130.json"),
    )
    .unwrap();
    let timeline = WarningTimeline::from_messages(parse_nws_alerts(&json).unwrap().0);
    // A blank frame at KEVX (Red Bay FL): nothing but the background.
    let kevx = darxen_core::sites::by_icao("KEVX").unwrap();
    let mut raster = RadarRaster::mock();
    raster.geometry = SweepGeometry::Grid { cols: 1, rows: 1, cell_km: 200.0 };
    raster.max_range_km = 100.0;
    raster.levels = vec![0];
    (raster.site_lat, raster.site_lon) = (kevx.lat_deg, kevx.lon_deg);
    let projection = RadarProjection::new(kevx.lat_deg, kevx.lon_deg, MapExtent::Hemisphere).unwrap();
    let lines_at = |t: &str| -> Vec<FrameLines> {
        let at = chrono_time(t);
        timeline
            .active_at(at)
            .into_iter()
            .map(|w| {
                let s = w.style();
                let style =
                    LineStyle { color: s.color, width_px: s.width_px, dash: None, casing: Some(WARNING_CASING) };
                FrameLines::ring(&w.project(&projection), style)
            })
            .collect()
    };

    let renderer = Renderer::new().expect("a GPU adapter is required for this test");
    let options = FrameOptions::new(SIZE, SIZE);
    let sweep = renderer.prepare_sweep(&raster);
    let issued = lines_at("2026-11-30T00:23:00Z");
    let [tornado] = &issued[..] else { panic!("one warning at its issue time: {issued:?}") };
    assert_eq!(tornado.segments_km.len(), 8 * 4, "nine vertices, closed: eight edges");
    let rgba = renderer.render_prepared_with_lines_rgba(&sweep, None, &issued, &options).unwrap();

    // The middle of the polygon's longest edge.
    let g = options.view.geometry(SIZE, SIZE, raster.max_range_km);
    let edge = tornado
        .segments_km
        .chunks(4)
        .max_by(|a, b| (a[2] - a[0]).hypot(a[3] - a[1]).total_cmp(&(b[2] - b[0]).hypot(b[3] - b[1])))
        .unwrap();
    let PxPoint { x_px: x, y_px: y } =
        g.km_to_px(Point { x_km: (edge[0] + edge[2]) / 2.0, y_km: (edge[1] + edge[3]) / 2.0 });
    let (px, py) = (x as u32, y as u32);
    let red = [0xFF, 0x20, 0x20];
    let near_red = |p: [u8; 4]| p[..3].iter().zip(red).all(|(&a, b)| a.abs_diff(b) <= 40);
    let around: Vec<[u8; 4]> = (py - 1..=py + 1).flat_map(|y| (px - 1..=px + 1).map(move |x| (x, y))).map(|(x, y)| pixel(&rgba, SIZE, x, y)).collect();
    assert!(around.iter().any(|&p| near_red(p)), "the edge at ({px}, {py}) is tornado red: {around:?}");

    // After the 00:45 cancel: the same spot is the background.
    let cancelled = lines_at("2026-11-30T00:46:00Z");
    assert!(cancelled.is_empty());
    let rgba = renderer.render_prepared_with_lines_rgba(&sweep, None, &cancelled, &options).unwrap();
    assert!((py - 1..=py + 1).all(|y| (px - 1..=px + 1).all(|x| pixel(&rgba, SIZE, x, y) == DEFAULT_BACKGROUND)));
}

fn chrono_time(s: &str) -> darxen_fetch::chrono::DateTime<darxen_fetch::chrono::Utc> {
    darxen_fetch::chrono::DateTime::parse_from_rfc3339(s).unwrap().to_utc()
}
