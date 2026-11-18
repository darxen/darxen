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
    /// Segments projected but entirely outside `max_range_km`.
    pub segments_culled: usize,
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
    /// bounding box and segments by range.
    pub fn project(&self, projection: &RadarProjection) -> LineSegments {
        let mut out = LineSegments::default();
        out.stats.shapes_ignored = self.ignored;
        for shape in &self.shapes {
            out.stats.shapes += 1;
            if !projection.bbox_may_intersect(&shape.bbox) {
                out.stats.shapes_culled += 1;
                continue;
            }
            for part in &shape.parts {
                projection.append_line(&self.points[part.clone()], &mut out);
            }
        }
        out
    }
}

