use std::io::Cursor;

use darxen_core::geo::LatLon;
use darxen_core::overlay::{
    LineSegments, MapExtent, OverlayError, ParsedLayer, RadarProjection, DEFAULT_LOD_TOLERANCES_KM, EARTH_RADIUS_KM,
};
use shapefile::{Point, Polygon, PolygonRing, Polyline, ShapeWriter};

/// KTBW (Tampa Bay) from the P94 fixture's PDB.
const KTBW: (f64, f64) = (27.705, -82.402);
const KM_PER_DEGREE: f64 = EARTH_RADIUS_KM * std::f64::consts::PI / 180.0;

fn ktbw(max_range_km: f64) -> RadarProjection {
    RadarProjection::new(KTBW.0, KTBW.1, MapExtent::Range(max_range_km)).unwrap()
}

/// Parses `shp` and projects it around `p`.
fn project_bytes(shp: &[u8], p: &RadarProjection) -> Result<LineSegments, OverlayError> {
    Ok(ParsedLayer::parse_bytes(shp)?.project(p))
}

fn close(actual: f64, expected: f64, tol: f64) -> bool {
    (actual - expected).abs() <= tol
}

fn write_shapefile<S: shapefile::record::EsriShape>(shapes: &[S]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        // `write_shapes` consumes the writer and finalizes the header.
        ShapeWriter::new(&mut buf).write_shapes(shapes).unwrap();
    }
    buf.into_inner()
}

fn segments(out: &LineSegments) -> Vec<[f32; 4]> {
    out.coords.as_chunks::<4>().0.to_vec()
}

// ---------------------------------------------------------------------------
// Projection
// ---------------------------------------------------------------------------

#[test]
fn site_projects_to_origin() {
    let (x, y) = ktbw(460.0).project(KTBW.1, KTBW.0);
    assert!(x.abs() < 1e-9 && y.abs() < 1e-9, "({x}, {y})");
}

#[test]
fn cardinal_directions_and_scale() {
    let p = ktbw(460.0);
    let (x, y) = p.project(KTBW.1, KTBW.0 + 1.0);
    assert!(close(x, 0.0, 1e-9) && close(y, KM_PER_DEGREE, 1e-6), "north: ({x}, {y})");
    let (x, y) = p.project(KTBW.1, KTBW.0 - 1.0);
    assert!(close(x, 0.0, 1e-9) && close(y, -KM_PER_DEGREE, 1e-6), "south: ({x}, {y})");

    let equator = RadarProjection::new(0.0, 0.0, MapExtent::Range(460.0)).unwrap();
    let (x, y) = equator.project(1.0, 0.0);
    assert!(close(x, KM_PER_DEGREE, 1e-6) && close(y, 0.0, 1e-9), "east: ({x}, {y})");
    let (x, y) = equator.project(-1.0, 0.0);
    assert!(close(x, -KM_PER_DEGREE, 1e-6) && close(y, 0.0, 1e-9), "west: ({x}, {y})");
}

#[test]
fn distance_and_bearing_match_spherical_trigonometry() {
    // KTBW → Miami, checked against the spherical law of cosines and the
    // standard forward-azimuth formula, computed independently here.
    let (lat2, lon2) = (25.7617_f64, -80.1918_f64);
    let (p1, p2) = (KTBW.0.to_radians(), lat2.to_radians());
    let dl = (lon2 - KTBW.1).to_radians();
    let expected_km =
        EARTH_RADIUS_KM * (p1.sin() * p2.sin() + p1.cos() * p2.cos() * dl.cos()).acos();
    let expected_bearing =
        (dl.sin() * p2.cos()).atan2(p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos());

    let (x, y) = ktbw(460.0).project(lon2, lat2);
    assert!(close(x.hypot(y), expected_km, 1e-6), "range {} vs {expected_km}", x.hypot(y));
    assert!(close(x.atan2(y), expected_bearing, 1e-9), "bearing");
    assert!(x > 0.0 && y < 0.0, "Miami is south-east of Tampa");
    assert!(close(expected_km, 308.0, 2.0), "sanity: KTBW (Ruskin) to Miami is ~308 km, got {expected_km}");
}

#[test]
fn projection_is_continuous_across_the_antimeridian() {
    let p = RadarProjection::new(0.0, 179.5, MapExtent::Range(460.0)).unwrap();
    let (x, y) = p.project(-179.5, 0.0);
    assert!(close(x, KM_PER_DEGREE, 1e-6) && close(y, 0.0, 1e-9), "({x}, {y})");

    // Bounding-box culling wraps too: a line just across the antimeridian is
    // kept, one 10° beyond it is culled.
    let near = Polyline::new(vec![Point::new(-180.0, 0.0), Point::new(-179.0, 0.0)]);
    let far = Polyline::new(vec![Point::new(-170.0, 0.0), Point::new(-160.0, 0.0)]);
    let out = project_bytes(&write_shapefile(&[near, far]), &p).unwrap();
    assert_eq!((out.stats.shapes, out.stats.shapes_culled, out.segment_count()), (2, 1, 1));
}

#[test]
fn invalid_parameters_are_rejected() {
    for (lat, lon, range) in [(91.0, 0.0, 1.0), (0.0, 181.0, 1.0), (0.0, 0.0, 0.0), (f64::NAN, 0.0, 1.0)] {
        assert!(matches!(
            RadarProjection::new(lat, lon, MapExtent::Range(range)),
            Err(OverlayError::InvalidParameters(_))
        ));
    }
}

// ---------------------------------------------------------------------------
// Packing and culling
// ---------------------------------------------------------------------------

#[test]
fn polyline_packs_consecutive_vertex_pairs_in_order() {
    let p = ktbw(460.0);
    let vertices = [(-82.402, 27.705), (-82.402, 28.705), (-81.402, 28.705)];
    let line = Polyline::new(vertices.iter().map(|&(x, y)| Point::new(x, y)).collect());
    let shp = write_shapefile(&[line]);

    let out = project_bytes(&shp, &p).unwrap();
    let projected: Vec<(f32, f32)> = vertices
        .iter()
        .map(|&(lon, lat)| {
            let (x, y) = p.project(lon, lat);
            (x as f32, y as f32)
        })
        .collect();

    assert_eq!(out.segment_count(), 2);
    assert_eq!(out.coords.len(), 8);
    assert_eq!(
        segments(&out),
        vec![
            [projected[0].0, projected[0].1, projected[1].0, projected[1].1],
            [projected[1].0, projected[1].1, projected[2].0, projected[2].1],
        ]
    );
    assert_eq!(out.stats.shapes, 1);
    assert_eq!(out.stats.segments, 2);
}

#[test]
fn separate_parts_are_never_bridged() {
    let line = Polyline::with_parts(vec![
        vec![Point::new(-82.5, 27.5), Point::new(-82.4, 27.6)],
        vec![Point::new(-81.5, 28.5), Point::new(-81.4, 28.6)],
    ]);
    let out = project_bytes(&write_shapefile(&[line]), &ktbw(460.0)).unwrap();
    assert_eq!(out.segment_count(), 2, "two parts of two vertices = two segments, not three");
}

#[test]
fn polygon_outline_includes_closing_edge() {
    let corners = [(-82.5, 27.5), (-82.0, 27.5), (-82.0, 28.0), (-82.5, 28.0)];
    let ring = PolygonRing::Outer(corners.iter().map(|&(x, y)| Point::new(x, y)).collect());
    let shp = write_shapefile(&[Polygon::new(ring)]);
    let out = project_bytes(&shp, &ktbw(460.0)).unwrap();

    assert_eq!(out.segment_count(), 4);
    let segs = segments(&out);
    let first = segs.first().unwrap();
    let last = segs.last().unwrap();
    assert_eq!((last[2], last[3]), (first[0], first[1]), "ring closes on its first vertex");
}

#[test]
fn distant_shapes_are_culled_before_projection() {
    let paris = Polyline::new(vec![Point::new(2.35, 48.85), Point::new(2.40, 48.90)]);
    let tampa = Polyline::new(vec![Point::new(-82.46, 27.95), Point::new(-82.40, 28.00)]);
    let out = project_bytes(&write_shapefile(&[paris, tampa]), &ktbw(460.0)).unwrap();
    assert_eq!(out.stats.shapes, 2);
    assert_eq!(out.stats.shapes_culled, 1);
    assert_eq!(out.stats.segments_culled, 0, "culled shape was never projected");
    assert_eq!(out.segment_count(), 1);
}

#[test]
fn garbage_input_is_a_shapefile_error() {
    assert!(matches!(
        project_bytes(&[0u8; 200], &ktbw(460.0)),
        Err(OverlayError::Shapefile(_))
    ));
}

/// Distance (km) from the radar to the closest point of segment a→b.
fn distance_to_segment(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (-(a.0 * dx + a.1 * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (a.0 + t * dx).hypot(a.1 + t * dy)
}

// ---------------------------------------------------------------------------
// Real data
// ---------------------------------------------------------------------------

#[test]
fn us_states_around_ktbw() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/states.shp");
    let file = std::fs::File::open(path).unwrap();
    let p = ktbw(460.0);
    let out = ParsedLayer::parse(std::io::BufReader::new(file)).unwrap().project(&p);

    assert!(out.stats.shapes > 50, "{:?}", out.stats);
    assert!(out.stats.shapes_culled > out.stats.shapes / 2, "most states are far away: {:?}", out.stats);
    assert!(out.segment_count() > 500, "{:?}", out.stats);
    assert_eq!(out.coords.len(), 4 * out.stats.segments);

    // Every emitted segment passes within range; no endpoint is absurdly far.
    for s in segments(&out) {
        let (a, b) = ((f64::from(s[0]), f64::from(s[1])), (f64::from(s[2]), f64::from(s[3])));
        assert!(distance_to_segment(a, b) <= 460.5, "{s:?}");
        assert!(a.0.hypot(a.1) < 1500.0 && b.0.hypot(b.1) < 1500.0, "{s:?}");
    }

    // Florida's Gulf coast lies just west of the radar: some segment must pass
    // within 60 km of it, west of the origin.
    let near_west = segments(&out).iter().any(|s| s[0] < 0.0 && s[0].hypot(s[1]) < 60.0);
    assert!(near_west, "expected coastline west of KTBW");
}

#[test]
fn parsed_layer_reprojects_without_reparsing() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/states.shp");
    let bytes = std::fs::read(path).unwrap();
    let layer = ParsedLayer::parse_bytes(&bytes).unwrap();
    assert!(layer.shape_count() > 50 && layer.point_count() > layer.shape_count());

    // KTBW, then KOKX (New York): one parse serves both sites, identically to
    // a fresh parse per site.
    for (lat, lon) in [KTBW, (40.866, -72.864)] {
        let p = RadarProjection::new(lat, lon, MapExtent::Range(460.0)).unwrap();
        let once = layer.project(&p);
        assert_eq!(once, project_bytes(&bytes, &p).unwrap());
        assert!(once.segment_count() > 500, "{lat}, {lon}: {:?}", once.stats);
    }
}

#[test]
fn parsed_layer_counts_ignored_shapes() {
    let points = [Point::new(KTBW.1, KTBW.0)];
    let layer = ParsedLayer::parse_bytes(&write_shapefile(&points)).unwrap();
    assert_eq!(layer.shape_count(), 0);
    let out = layer.project(&ktbw(460.0));
    assert_eq!((out.stats.shapes, out.stats.shapes_ignored, out.segment_count()), (0, 1, 0));
}

// ---------------------------------------------------------------------------
// Unlimited extent, inverse projection and level of detail
// ---------------------------------------------------------------------------

#[test]
fn unproject_inverts_project() {
    // A small deterministic generator: no extra dependencies.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for (lat0, lon0) in [(0.0, 0.0), (27.0, -82.4), (61.0, -150.0), (13.45, 144.8)] {
        let p = RadarProjection::new(lat0, lon0, MapExtent::Hemisphere).unwrap();
        assert_eq!(p.unproject(0.0, 0.0), LatLon::new(lat0, lon0), "ρ = 0 is the site");
        for _ in 0..2000 {
            let (bearing, distance) = (next() * std::f64::consts::TAU, next() * 9000.0);
            let (dx, dy) = (distance * bearing.sin(), distance * bearing.cos());
            let LatLon { lat_deg: lat, lon_deg: lon } = p.unproject(dx, dy);
            assert!((-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat));
            let (x, y) = p.project(lon, lat);
            let back = p.unproject(x, y);
            let dlon = ((back.lon_deg - lon + 540.0) % 360.0 - 180.0).abs();
            let close = dlon < 1e-6 && (back.lat_deg - lat).abs() < 1e-6;
            assert!(close, "site ({lat0}, {lon0}): {back:?} vs ({lon}, {lat})");
            assert!((x - dx).abs() < 1e-6 && (y - dy).abs() < 1e-6, "round trip in km");
        }
    }
}

#[test]
fn hemisphere_keeps_far_states_and_drops_the_antipode() {
    let p = RadarProjection::new(KTBW.0, KTBW.1, MapExtent::Hemisphere).unwrap();
    // ~3,000 km away (Montana) and past 90° (Indian Ocean).
    let near = Polyline::new(vec![Point::new(-110.0, 46.0), Point::new(-109.0, 46.5)]);
    let far = Polyline::new(vec![Point::new(80.0, -20.0), Point::new(81.0, -21.0)]);
    let out = project_bytes(&write_shapefile(&[near, far]), &p).unwrap();
    assert_eq!(out.segment_count(), 1);
    let (x, y) = (f64::from(out.coords[0]), f64::from(out.coords[1]));
    assert!(x.hypot(y) > 2500.0, "kept the far segment: {} km", x.hypot(y));
}

#[test]
fn lod_level_zero_is_full_detail() {
    let states = ParsedLayer::parse_bytes(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/states.shp")).unwrap())
        .unwrap();
    for extent in [MapExtent::Range(460.0), MapExtent::Hemisphere] {
        let p = RadarProjection::new(KTBW.0, KTBW.1, extent).unwrap();
        let levels = states.project_lod(&p, &DEFAULT_LOD_TOLERANCES_KM);
        assert_eq!(levels.len(), DEFAULT_LOD_TOLERANCES_KM.len());
        assert_eq!(levels[0], states.project(&p));
        let counts: Vec<_> = levels.iter().map(LineSegments::segment_count).collect();
        assert!(counts.windows(2).all(|w| w[0] >= w[1]), "coarser levels are smaller: {counts:?}");
        assert!(counts[7] < counts[0] / 4, "{extent:?}: {counts:?}");
    }
}

#[test]
fn coarse_levels_drop_sub_tolerance_parts() {
    let p = ktbw(460.0);
    let km = |x: f64, y: f64| Point::new(KTBW.1 + x / (KM_PER_DEGREE * KTBW.0.to_radians().cos()), KTBW.0 + y / KM_PER_DEGREE);
    let square = |x: f64, y: f64, side: f64| {
        Polygon::new(PolygonRing::Outer(vec![km(x, y), km(x, y + side), km(x + side, y + side), km(x + side, y), km(x, y)]))
    };
    let lines = write_shapefile(&[
        Polyline::new(vec![km(0.0, 0.0), km(3.0, 0.0)]),   // 3 km spur: dropped at 4 km
        Polyline::new(vec![km(0.0, 50.0), km(100.0, 50.0)]), // 100 km straight border: kept
    ]);
    let rings = write_shapefile(&[square(-50.0, -50.0, 5.0), square(50.0, -50.0, 20.0)]); // 7 km and 28 km across
    let levels_of = |bytes: &[u8]| ParsedLayer::parse_bytes(bytes).unwrap().project_lod(&p, &[0.0, 4.0]);

    let open = levels_of(&lines);
    assert_eq!(open[0].segment_count(), 2, "full detail keeps everything");
    assert_eq!(open[1].segment_count(), 1, "the spur is gone, the border stays");
    assert_eq!(open[1].stats.parts_pruned, 1);
    let (x1, x2) = (open[1].coords[0], open[1].coords[2]);
    assert!((x2 - x1).abs() > 95.0, "kept the long border: {x1}..{x2}");

    let closed = levels_of(&rings);
    assert_eq!(closed[0].segment_count(), 8);
    assert_eq!(closed[1].segment_count(), 4, "the 7 km islet is gone");
    assert_eq!(closed[1].stats.parts_pruned, 1);
}

/// `cargo test -p darxen_core --release --test overlay_test -- --ignored --nocapture`
#[test]
#[ignore = "benchmark: run with --ignored --nocapture"]
fn lod_benchmark_standard_layers_from_ktbw() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/assets/shapefiles");
    let p = RadarProjection::new(KTBW.0, KTBW.1, MapExtent::Hemisphere).unwrap();
    let (mut total_time, mut total_bytes) = (std::time::Duration::ZERO, 0usize);
    for name in ["states", "counties", "rivers", "highways"] {
        let layer = ParsedLayer::parse_bytes(&std::fs::read(format!("{dir}/{name}.shp")).unwrap()).unwrap();
        let started = std::time::Instant::now();
        let levels = layer.project_lod(&p, &DEFAULT_LOD_TOLERANCES_KM);
        let elapsed = started.elapsed();
        total_time += elapsed;
        let bytes: usize = levels.iter().map(|l| l.coords.len() * 4).sum();
        total_bytes += bytes;
        let counts: Vec<_> = levels.iter().map(LineSegments::segment_count).collect();
        println!(
            "{name:9} {:>8} points  segments per level {counts:?}  {:.1} MB  {elapsed:.0?}",
            layer.point_count(),
            bytes as f64 / 1e6
        );
    }
    println!("total {:.1} MB in {total_time:.0?} (targets: < 35 MB, < 400 ms in release)", total_bytes as f64 / 1e6);
    assert!(total_bytes < 35_000_000, "over the 35 MB budget");
}
