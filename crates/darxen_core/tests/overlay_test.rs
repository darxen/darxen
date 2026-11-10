use std::io::Cursor;

use darxen_core::{
    overlay::EARTH_RADIUS_KM, project_shapefile, project_shapefile_bytes, LineSegments,
    OverlayError, ParsedLayer, RadarProjection,
};
use shapefile::{Point, Polygon, PolygonRing, Polyline, Shape, ShapeWriter};

/// KTBW (Tampa Bay) from the P94 fixture's PDB.
const KTBW: (f64, f64) = (27.705, -82.402);
const KM_PER_DEGREE: f64 = EARTH_RADIUS_KM * std::f64::consts::PI / 180.0;

fn ktbw(max_range_km: f64) -> RadarProjection {
    RadarProjection::new(KTBW.0, KTBW.1, max_range_km).unwrap()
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

    let equator = RadarProjection::new(0.0, 0.0, 460.0).unwrap();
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
    let p = RadarProjection::new(0.0, 179.5, 460.0).unwrap();
    let (x, y) = p.project(-179.5, 0.0);
    assert!(close(x, KM_PER_DEGREE, 1e-6) && close(y, 0.0, 1e-9), "({x}, {y})");
    assert!(p.may_intersect(-180.0, -1.0, -179.0, 1.0));
    assert!(!p.may_intersect(-170.0, -1.0, -160.0, 1.0));
}

#[test]
fn invalid_parameters_are_rejected() {
    for (lat, lon, range) in [(91.0, 0.0, 1.0), (0.0, 181.0, 1.0), (0.0, 0.0, 0.0), (f64::NAN, 0.0, 1.0)] {
        assert!(matches!(
            RadarProjection::new(lat, lon, range),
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

    let out = project_shapefile_bytes(&shp, &p).unwrap();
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
    let out = project_shapefile_bytes(&write_shapefile(&[line]), &ktbw(460.0)).unwrap();
    assert_eq!(out.segment_count(), 2, "two parts of two vertices = two segments, not three");
}

#[test]
fn polygon_outline_includes_closing_edge() {
    let corners = [(-82.5, 27.5), (-82.0, 27.5), (-82.0, 28.0), (-82.5, 28.0)];
    let ring = PolygonRing::Outer(corners.iter().map(|&(x, y)| Point::new(x, y)).collect());
    let shp = write_shapefile(&[Polygon::new(ring)]);
    let out = project_shapefile_bytes(&shp, &ktbw(460.0)).unwrap();

    assert_eq!(out.segment_count(), 4);
    let segs = segments(&out);
    let first = segs.first().unwrap();
    let last = segs.last().unwrap();
    assert_eq!((last[2], last[3]), (first[0], first[1]), "ring closes on its first vertex");
}

#[test]
fn segments_are_culled_against_the_range_circle() {
    let p = ktbw(100.0);
    let deg = 100.0 / KM_PER_DEGREE; // 100 km in degrees of latitude
    let mut out = LineSegments::default();

    // Entirely north of the circle: dropped.
    p.append_line(&[Point::new(KTBW.1 - 1.0, KTBW.0 + 2.0 * deg), Point::new(KTBW.1 + 1.0, KTBW.0 + 2.0 * deg)], &mut out);
    assert_eq!((out.stats.segments, out.stats.segments_culled), (0, 1));

    // A chord through the circle with both endpoints outside it: kept.
    p.append_line(&[Point::new(KTBW.1 - 3.0, KTBW.0), Point::new(KTBW.1 + 3.0, KTBW.0)], &mut out);
    assert_eq!((out.stats.segments, out.stats.segments_culled), (1, 1));

    // One endpoint inside: kept.
    p.append_line(&[Point::new(KTBW.1, KTBW.0), Point::new(KTBW.1, KTBW.0 + 3.0 * deg)], &mut out);
    assert_eq!(out.segment_count(), 2);
}

#[test]
fn distant_shapes_are_culled_before_projection() {
    let paris = Polyline::new(vec![Point::new(2.35, 48.85), Point::new(2.40, 48.90)]);
    let tampa = Polyline::new(vec![Point::new(-82.46, 27.95), Point::new(-82.40, 28.00)]);
    let out = project_shapefile_bytes(&write_shapefile(&[paris, tampa]), &ktbw(460.0)).unwrap();
    assert_eq!(out.stats.shapes, 2);
    assert_eq!(out.stats.shapes_culled, 1);
    assert_eq!(out.stats.segments_culled, 0, "culled shape was never projected");
    assert_eq!(out.segment_count(), 1);
}

#[test]
fn non_line_shapes_are_ignored() {
    let p = ktbw(460.0);
    let mut out = LineSegments::default();
    p.append_shape(&Shape::Point(Point::new(KTBW.1, KTBW.0)), &mut out);
    p.append_shape(&Shape::NullShape, &mut out);
    assert_eq!(out.stats.shapes_ignored, 2);
    assert!(out.coords.is_empty());
}

#[test]
fn garbage_input_is_a_shapefile_error() {
    assert!(matches!(
        project_shapefile_bytes(&[0u8; 200], &ktbw(460.0)),
        Err(OverlayError::Shapefile(_))
    ));
}

// ---------------------------------------------------------------------------
// Real data
// ---------------------------------------------------------------------------

#[test]
fn us_states_around_ktbw() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/states.shp");
    let file = std::fs::File::open(path).unwrap();
    let p = ktbw(460.0);
    let out = project_shapefile(std::io::BufReader::new(file), &p).unwrap();

    assert!(out.stats.shapes > 50, "{:?}", out.stats);
    assert!(out.stats.shapes_culled > out.stats.shapes / 2, "most states are far away: {:?}", out.stats);
    assert!(out.segment_count() > 500, "{:?}", out.stats);
    assert_eq!(out.coords.len(), 4 * out.stats.segments);

    // Every emitted segment passes within range; no endpoint is absurdly far.
    for s in segments(&out) {
        let (a, b) = ((f64::from(s[0]), f64::from(s[1])), (f64::from(s[2]), f64::from(s[3])));
        assert!(p.segment_in_range(a, b) || RadarProjection::new(KTBW.0, KTBW.1, 460.5).unwrap().segment_in_range(a, b));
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
    // parsing per site.
    for (lat, lon) in [KTBW, (40.866, -72.864)] {
        let p = RadarProjection::new(lat, lon, 460.0).unwrap();
        let once = layer.project(&p);
        assert_eq!(once, project_shapefile_bytes(&bytes, &p).unwrap());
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
