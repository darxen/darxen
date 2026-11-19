//! Line and polygon layers: parse a shapefile once, project it per site.

use std::{
    io::{Cursor, Read, Seek},
    ops::Range,
};

use shapefile::{
    record::{traits::HasXY, GenericBBox},
    Point, Shape, ShapeReader,
};

use super::{OverlayError, RadarProjection};

/// Counters describing what culling did; useful for logging and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayStats {
    /// Line or polygon shapes read.
    pub shapes: usize,
    /// Shapes skipped by the geographic bounding-box test (never projected).
    pub shapes_culled: usize,
    /// Non-line shapes (points, multipoints, multipatches, nulls) ignored.
    pub shapes_ignored: usize,
    /// Segments emitted.
    pub segments: usize,
    /// Segments projected but entirely outside the projection's extent.
    pub segments_culled: usize,
    /// Simplified parts dropped as smaller than their level's tolerance.
    pub parts_pruned: usize,
}

/// Projected line segments ready for GPU batch drawing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineSegments {
    /// `[x1, y1, x2, y2, …]` in km; x east, y north. Length = 4 × segments.
    pub coords: Vec<f32>,
    /// Culling statistics.
    pub stats: OverlayStats,
}

impl LineSegments {
    /// Number of segments in [`LineSegments::coords`].
    pub fn segment_count(&self) -> usize {
        self.coords.len() / 4
    }
}


/// One line or polygon shape of a [`ParsedLayer`].
#[derive(Debug, Clone, PartialEq)]
struct ParsedShape {
    /// Geographic bounds (x = longitude, y = latitude), for culling.
    bbox: GenericBBox<Point>,
    /// Vertex runs as index ranges into [`ParsedLayer::points`].
    parts: Vec<Range<usize>>,
}

/// A line/polygon shapefile held in memory, ready to project around any site.
///
/// Parsing (record decoding, M/Z stripping, ring flattening) happens once in
/// [`ParsedLayer::parse`]; [`ParsedLayer::project`] then only culls by
/// bounding box and projects vertices. Polylines keep their parts; polygons
/// keep their ring outlines (closed, so the closing edge is drawn).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedLayer {
    shapes: Vec<ParsedShape>,
    /// Every vertex of every part, (lon, lat) degrees, contiguous.
    points: Vec<Point>,
    /// Shapes that were not lines or polygons (points, nulls, …).
    ignored: usize,
}

impl ParsedLayer {
    /// Reads every shape from a `.shp` stream.
    pub fn parse<R: Read + Seek>(shp: R) -> Result<Self, OverlayError> {
        let mut reader = ShapeReader::new(shp)?;
        let mut layer = ParsedLayer::default();
        for shape in reader.iter_shapes() {
            layer.push(&shape?);
        }
        layer.points.shrink_to_fit();
        layer.shapes.shrink_to_fit();
        Ok(layer)
    }

    /// [`ParsedLayer::parse`] over an in-memory `.shp` file.
    pub fn parse_bytes(shp: &[u8]) -> Result<Self, OverlayError> {
        Self::parse(Cursor::new(shp))
    }

    /// Line and polygon shapes held.
    pub fn shape_count(&self) -> usize {
        self.shapes.len()
    }

    /// Vertices held, over all shapes.
    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    fn push(&mut self, shape: &Shape) {
        match shape {
            Shape::Polyline(s) => self.push_parts(s.bbox(), s.parts().iter().map(Vec::as_slice)),
            Shape::PolylineM(s) => self.push_parts(s.bbox(), s.parts().iter().map(Vec::as_slice)),
            Shape::PolylineZ(s) => self.push_parts(s.bbox(), s.parts().iter().map(Vec::as_slice)),
            Shape::Polygon(s) => self.push_parts(s.bbox(), s.rings().iter().map(|r| r.points())),
            Shape::PolygonM(s) => self.push_parts(s.bbox(), s.rings().iter().map(|r| r.points())),
            Shape::PolygonZ(s) => self.push_parts(s.bbox(), s.rings().iter().map(|r| r.points())),
            Shape::NullShape
            | Shape::Point(_)
            | Shape::PointM(_)
            | Shape::PointZ(_)
            | Shape::Multipoint(_)
            | Shape::MultipointM(_)
            | Shape::MultipointZ(_)
            | Shape::Multipatch(_) => self.ignored += 1,
        }
    }

    fn push_parts<'a, P, I>(&mut self, bbox: &GenericBBox<P>, parts: I)
    where
        P: HasXY + 'a,
        I: IntoIterator<Item = &'a [P]>,
    {
        let parts = parts
            .into_iter()
            .map(|part| {
                let start = self.points.len();
                self.points.extend(part.iter().map(|p| Point::new(p.x(), p.y())));
                start..self.points.len()
            })
            .collect();
        self.shapes.push(ParsedShape {
            bbox: GenericBBox {
                min: Point::new(bbox.min.x(), bbox.min.y()),
                max: Point::new(bbox.max.x(), bbox.max.y()),
            },
            parts,
        });
    }

    /// Projects every shape around `projection`'s site, culling shapes by
    /// bounding box and segments by extent, at full detail.
    pub fn project(&self, projection: &RadarProjection) -> LineSegments {
        self.project_lod(projection, &[0.0]).pop().unwrap_or_default()
    }

    /// Projects every shape once and returns one [`LineSegments`] per entry
    /// of `tolerances_km`: each polyline simplified with Douglas–Peucker on
    /// the *projected* coordinates, so no vertex moves more than that many
    /// km (0 keeps every vertex, the same output as [`project`](Self::project)).
    ///
    /// Coarse levels are for zoomed-out views: [`DEFAULT_LOD_TOLERANCES_KM`]
    /// pairs with a renderer that picks the coarsest level whose tolerance
    /// is under a pixel on screen. At those levels, parts that would draw as
    /// sub-pixel dots or slivers (see `is_sub_tolerance`) are dropped
    /// entirely: Douglas–Peucker always keeps a part's two ends, so
    /// thousands of short spurs and islets would otherwise survive every
    /// level.
    pub fn project_lod(&self, projection: &RadarProjection, tolerances_km: &[f64]) -> Vec<LineSegments> {
        let mut levels = vec![LineSegments::default(); tolerances_km.len()];
        let mut projected = Vec::new();
        let mut kept = Vec::new();
        for level in &mut levels {
            level.stats.shapes_ignored = self.ignored;
        }
        for shape in &self.shapes {
            let culled = !projection.bbox_may_intersect(&shape.bbox);
            for level in &mut levels {
                level.stats.shapes += 1;
                level.stats.shapes_culled += usize::from(culled);
            }
            if culled {
                continue;
            }
            for part in &shape.parts {
                projected.clear();
                projected.extend(self.points[part.clone()].iter().map(|p| projection.project(p.x, p.y)));
                for (level, &tolerance) in levels.iter_mut().zip(tolerances_km) {
                    if tolerance > 0.0 {
                        kept.clear();
                        kept.extend(simplify(&projected, tolerance).into_iter().map(|i| projected[i]));
                        if is_sub_tolerance(&kept, tolerance) {
                            level.stats.parts_pruned += 1;
                            continue;
                        }
                        projection.append_projected(&kept, level);
                    } else {
                        projection.append_projected(&projected, level);
                    }
                }
            }
        }
        levels
    }
}

/// Simplification tolerances (km) for [`ParsedLayer::project_lod`]: full
/// detail, then one level per halving of the scale, so a renderer picking
/// the coarsest level under a fixed on-screen error (half a pixel in
/// `darxen-render`, ¾ px in the app) simplifies from about 2–3 px/km down
/// and every factor of 2 in zoom has its own level.
pub const DEFAULT_LOD_TOLERANCES_KM: [f64; 8] = [0.0, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];

/// Whether a simplified part would draw as a sub-tolerance dot or sliver: a
/// lone segment shorter than `tolerance`, or a closed ring whose bounding
/// box diagonal is under 2 × `tolerance` (at the half-pixel rule, under a
/// pixel across).
fn is_sub_tolerance(part: &[(f64, f64)], tolerance: f64) -> bool {
    let (Some(&first), Some(&last)) = (part.first(), part.last()) else {
        return true;
    };
    if part.len() > 2 && first == last {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for &(x, y) in part {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        return (x1 - x0).hypot(y1 - y0) < 2.0 * tolerance;
    }
    part.len() <= 2 && (last.0 - first.0).hypot(last.1 - first.1) < tolerance
}

/// Douglas–Peucker: indices of the vertices of `points` to keep so that no
/// dropped vertex lies more than `tolerance` from the simplified polyline.
/// The first and last vertices are always kept.
pub(super) fn simplify(points: &[(f64, f64)], tolerance: f64) -> Vec<usize> {
    let n = points.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0, n - 1)];
    let tolerance2 = tolerance * tolerance;
    while let Some((first, last)) = stack.pop() {
        let (a, b) = (points[first], points[last]);
        let (mut worst, mut worst_d2) = (0, 0.0);
        for (i, &p) in points.iter().enumerate().take(last).skip(first + 1) {
            let d2 = distance2_to_segment(p, a, b);
            if d2 > worst_d2 {
                (worst, worst_d2) = (i, d2);
            }
        }
        if worst_d2 > tolerance2 {
            keep[worst] = true;
            stack.push((first, worst));
            stack.push((worst, last));
        }
    }
    (0..n).filter(|&i| keep[i]).collect()
}

/// Squared distance from `p` to the segment a–b (to `a` when it is a point).
pub(super) fn distance2_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    qx * qx + qy * qy
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A noisy spiral: plenty of vertices to drop.
    fn spiral(n: usize) -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| {
                let t = i as f64 * 0.05;
                let wobble = ((i * 7919) % 13) as f64 * 0.03;
                ((10.0 + t) * t.cos() + wobble, (10.0 + t) * t.sin() - wobble)
            })
            .collect()
    }

    #[test]
    fn simplification_stays_within_tolerance() {
        let points = spiral(2000);
        for tolerance in [0.1, 1.0, 4.0, 16.0] {
            let kept = simplify(&points, tolerance);
            assert_eq!((kept[0], *kept.last().unwrap()), (0, points.len() - 1));
            assert!(kept.len() < points.len(), "{tolerance}: something dropped");
            // Every original vertex lies within tolerance of the segment spanning it.
            for pair in kept.windows(2) {
                let (a, b) = (points[pair[0]], points[pair[1]]);
                for &p in &points[pair[0]..=pair[1]] {
                    let d = distance2_to_segment(p, a, b).sqrt();
                    assert!(d <= tolerance + 1e-9, "tolerance {tolerance}: moved {d}");
                }
            }
        }
        assert_eq!(simplify(&points[..2], 5.0), [0, 1]);
        assert_eq!(simplify(&[], 5.0), Vec::<usize>::new());
    }

    #[test]
    fn closed_rings_keep_their_shape() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)];
        assert_eq!(simplify(&square, 1.0), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn sub_tolerance_parts_are_recognised() {
        let t = 4.0;
        assert!(is_sub_tolerance(&[(0.0, 0.0), (3.0, 0.0)], t), "3 km spur");
        assert!(!is_sub_tolerance(&[(0.0, 0.0), (100.0, 0.0)], t), "100 km straight border");
        let ring = |size: f64| vec![(0.0, 0.0), (size, 0.0), (size, size), (0.0, size), (0.0, 0.0)];
        assert!(is_sub_tolerance(&ring(5.0), t), "5 km islet: 7 km diagonal");
        assert!(!is_sub_tolerance(&ring(6.0), t), "8.5 km diagonal");
        assert!(!is_sub_tolerance(&[(0.0, 0.0), (1.0, 2.0), (2.0, 0.0)], t), "3 kept vertices: not a sliver");
    }
}
