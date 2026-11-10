//! Vector map overlays: ESRI Shapefile lines → radar-centred kilometre segments.
//!
//! Geometry is read with the [`shapefile`] crate. Each vertex is projected with
//! a spherical **azimuthal equidistant** projection centred on the radar:
//! distance from the origin is the great-circle distance to the site and the
//! direction is the true bearing. That is exactly the (range, azimuth) frame
//! the radar renderer uses, so overlays and radials line up at every range.
//! (A plain equirectangular projection drifts by kilometres at 460 km range.)
//!
//! Output is a flat `[x1, y1, x2, y2, …]` buffer of independent segments in
//! kilometres, x east and y **north** (flip y for screen space), suitable for
//! batched line drawing (`Canvas.drawRawPoints(PointMode.lines, …)`).

use std::{
    io::{Cursor, Read, Seek},
    ops::Range,
};

use shapefile::{
    dbase::{self, FieldValue, Record},
    record::{traits::HasXY, GenericBBox},
    Point, Shape, ShapeReader,
};
use thiserror::Error;

/// Mean Earth radius (IUGG), kilometres.
pub const EARTH_RADIUS_KM: f64 = 6_371.008_8;

/// Overlay construction failures.
#[derive(Debug, Error)]
pub enum OverlayError {
    /// The shapefile could not be read.
    #[error("shapefile: {0}")]
    Shapefile(#[from] shapefile::Error),
    /// The `.dbf` attribute table could not be read.
    #[error("dbf: {0}")]
    Dbase(#[from] dbase::Error),
    /// A required attribute column is missing from the `.dbf`.
    #[error("dbf has no {0} column")]
    MissingField(&'static str),
    /// Site coordinates or range were out of range / not finite.
    #[error("invalid projection parameters: {0}")]
    InvalidParameters(&'static str),
}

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

/// Azimuthal equidistant projection centred on a radar site, with culling.
#[derive(Debug, Clone, Copy)]
pub struct RadarProjection {
    lat0: f64,
    lon0_deg: f64,
    sin_lat0: f64,
    cos_lat0: f64,
    max_range_km: f64,
    /// Conservative geographic culling box: (lat_min, lat_max, half lon span).
    lat_min_deg: f64,
    lat_max_deg: f64,
    lon_half_span_deg: Option<f64>,
}

impl RadarProjection {
    /// Creates a projection for a site at (`lat_deg`, `lon_deg`) that keeps
    /// segments passing within `max_range_km` of it.
    pub fn new(lat_deg: f64, lon_deg: f64, max_range_km: f64) -> Result<Self, OverlayError> {
        if !(lat_deg.is_finite() && (-90.0..=90.0).contains(&lat_deg)) {
            return Err(OverlayError::InvalidParameters("site latitude must be in [-90, 90]"));
        }
        if !(lon_deg.is_finite() && (-180.0..=180.0).contains(&lon_deg)) {
            return Err(OverlayError::InvalidParameters("site longitude must be in [-180, 180]"));
        }
        if !(max_range_km.is_finite() && max_range_km > 0.0) {
            return Err(OverlayError::InvalidParameters("max range must be positive"));
        }

        let lat0 = lat_deg.to_radians();
        // Any point within range lies within this angular distance of the site.
        let reach_deg = (max_range_km / EARTH_RADIUS_KM).to_degrees();
        let lat_min_deg = lat_deg - reach_deg;
        let lat_max_deg = lat_deg + reach_deg;
        // Longitude span widens toward the pole-ward edge of the latitude band.
        let extreme_lat = lat_min_deg.abs().max(lat_max_deg.abs());
        let lon_half_span_deg = (extreme_lat < 89.0)
            .then(|| reach_deg / extreme_lat.to_radians().cos())
            .filter(|span| *span < 180.0);

        Ok(Self {
            lat0,
            lon0_deg: lon_deg,
            sin_lat0: lat0.sin(),
            cos_lat0: lat0.cos(),
            max_range_km,
            lat_min_deg,
            lat_max_deg,
            lon_half_span_deg,
        })
    }

    /// Projects WGS84 (`lon_deg`, `lat_deg`) to radar-relative (dx_km, dy_km).
    pub fn project(&self, lon_deg: f64, lat_deg: f64) -> (f64, f64) {
        let lat = lat_deg.to_radians();
        let dlon = (lon_deg - self.lon0_deg).to_radians();
        let (sin_lat, cos_lat) = lat.sin_cos();
        let (sin_dlon, cos_dlon) = dlon.sin_cos();

        // Haversine central angle (stable at short distances).
        let half_dlat = (lat - self.lat0) / 2.0;
        let half_dlon = dlon / 2.0;
        let h = half_dlat.sin().powi(2) + self.cos_lat0 * cos_lat * half_dlon.sin().powi(2);
        let distance_km = 2.0 * EARTH_RADIUS_KM * h.sqrt().min(1.0).asin();

        // Initial bearing, clockwise from north.
        let bearing = (sin_dlon * cos_lat)
            .atan2(self.cos_lat0 * sin_lat - self.sin_lat0 * cos_lat * cos_dlon);

        (distance_km * bearing.sin(), distance_km * bearing.cos())
    }

    /// True if a geographic bounding box may contain points within range.
    /// Conservative: never rejects a box that could matter.
    pub fn may_intersect(&self, lon_min: f64, lat_min: f64, lon_max: f64, lat_max: f64) -> bool {
        if lat_max < self.lat_min_deg || lat_min > self.lat_max_deg {
            return false;
        }
        let Some(half_span) = self.lon_half_span_deg else {
            return true;
        };
        if lon_max - lon_min >= 360.0 - 2.0 * half_span {
            return true;
        }
        // Test the box against the site window shifted by −360°, 0°, +360°.
        [-360.0, 0.0, 360.0].iter().any(|shift| {
            let lo = self.lon0_deg + shift - half_span;
            let hi = self.lon0_deg + shift + half_span;
            lon_max >= lo && lon_min <= hi
        })
    }

    /// True if `lat_deg` lies in the latitude band that can be within range.
    pub fn lat_band_contains(&self, lat_deg: f64) -> bool {
        (self.lat_min_deg..=self.lat_max_deg).contains(&lat_deg)
    }

    /// True if the segment a→b (km) passes within `max_range_km` of the site.
    pub fn segment_in_range(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (-(a.0 * dx + a.1 * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (px, py) = (a.0 + t * dx, a.1 + t * dy);
        px * px + py * py <= self.max_range_km * self.max_range_km
    }

    /// Projects a vertex run and appends its in-range segments to `out`.
    /// Consecutive vertices form segments; no segment joins separate runs.
    pub fn append_line<P: HasXY>(&self, points: &[P], out: &mut LineSegments) {
        let mut previous: Option<(f64, f64)> = None;
        for point in points {
            let current = self.project(point.x(), point.y());
            if let Some(start) = previous {
                if self.segment_in_range(start, current) {
                    out.coords.extend_from_slice(&[
                        start.0 as f32,
                        start.1 as f32,
                        current.0 as f32,
                        current.1 as f32,
                    ]);
                    out.stats.segments += 1;
                } else {
                    out.stats.segments_culled += 1;
                }
            }
            previous = Some(current);
        }
    }

    fn bbox_may_intersect<P: HasXY>(&self, bbox: &GenericBBox<P>) -> bool {
        self.may_intersect(bbox.min.x(), bbox.min.y(), bbox.max.x(), bbox.max.y())
    }

    fn append_parts<'a, P, I>(&self, bbox: &GenericBBox<P>, parts: I, out: &mut LineSegments)
    where
        P: HasXY + 'a,
        I: IntoIterator<Item = &'a [P]>,
    {
        out.stats.shapes += 1;
        if !self.bbox_may_intersect(bbox) {
            out.stats.shapes_culled += 1;
            return;
        }
        for part in parts {
            self.append_line(part, out);
        }
    }

    /// Appends one shape. Polylines contribute their parts; polygons
    /// contribute their ring outlines (rings are stored closed, so the
    /// closing edge is included). Other shape types are counted and ignored.
    pub fn append_shape(&self, shape: &Shape, out: &mut LineSegments) {
        match shape {
            Shape::Polyline(s) => self.append_parts(s.bbox(), s.parts().iter().map(Vec::as_slice), out),
            Shape::PolylineM(s) => self.append_parts(s.bbox(), s.parts().iter().map(Vec::as_slice), out),
            Shape::PolylineZ(s) => self.append_parts(s.bbox(), s.parts().iter().map(Vec::as_slice), out),
            Shape::Polygon(s) => self.append_parts(s.bbox(), s.rings().iter().map(|r| r.points()), out),
            Shape::PolygonM(s) => self.append_parts(s.bbox(), s.rings().iter().map(|r| r.points()), out),
            Shape::PolygonZ(s) => self.append_parts(s.bbox(), s.rings().iter().map(|r| r.points()), out),
            Shape::NullShape
            | Shape::Point(_)
            | Shape::PointM(_)
            | Shape::PointZ(_)
            | Shape::Multipoint(_)
            | Shape::MultipointM(_)
            | Shape::MultipointZ(_)
            | Shape::Multipatch(_) => out.stats.shapes_ignored += 1,
        }
    }
}

// ---------------------------------------------------------------------------
// Line layers: parse once, project per site
// ---------------------------------------------------------------------------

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

/// Reads every shape from a `.shp` stream and projects its lines.
///
/// To project one file around several sites, [`ParsedLayer::parse`] it once
/// and call [`ParsedLayer::project`] per site instead.
pub fn project_shapefile<R: Read + Seek>(
    shp: R,
    projection: &RadarProjection,
) -> Result<LineSegments, OverlayError> {
    Ok(ParsedLayer::parse(shp)?.project(projection))
}

/// [`project_shapefile`] over an in-memory `.shp` file.
pub fn project_shapefile_bytes(
    shp: &[u8],
    projection: &RadarProjection,
) -> Result<LineSegments, OverlayError> {
    project_shapefile(Cursor::new(shp), projection)
}

// ---------------------------------------------------------------------------
// Cities: Point geometry + .dbf attributes
// ---------------------------------------------------------------------------

/// A populated place projected around the radar.
#[derive(Debug, Clone, PartialEq)]
pub struct CityPoint {
    /// Display name, e.g. `Tampa` (NOAA's `_1` disambiguation suffix removed).
    pub name: String,
    /// Kilometres east of the radar.
    pub dx_km: f32,
    /// Kilometres north of the radar.
    pub dy_km: f32,
    /// Population (0 when unknown).
    pub population: u32,
}

/// A populated place as read from the shapefile, before projection.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCity {
    /// Display name, already cleaned with [`clean_city_name`].
    pub name: String,
    /// Longitude, decimal degrees.
    pub lon_deg: f64,
    /// Latitude, decimal degrees.
    pub lat_deg: f64,
    /// Population (0 when unknown).
    pub population: u32,
}

/// Name columns tried in order.
const NAME_FIELDS: [&str; 3] = ["NAME", "CITY", "NAMELSAD"];
/// Population columns tried in order (NOAA AWIPS cities use `POP_2010`).
const POPULATION_FIELDS: [&str; 4] = ["POP", "POP_2010", "POPULATION", "POP2010"];

/// Reads Point shapes with their `.dbf` rows.
///
/// Rows without a name are dropped. The result is sorted by population,
/// largest first (ties by name), which is the priority order for label
/// placement; [`project_parsed_cities`] keeps that order.
pub fn parse_cities<S: Read + Seek, D: Read + Seek>(
    shp: S,
    dbf: D,
) -> Result<Vec<ParsedCity>, OverlayError> {
    let dbf = dbase::Reader::new(dbf)?;
    let name_field = find_field(&dbf, &NAME_FIELDS).ok_or(OverlayError::MissingField("NAME"))?;
    let population_field = find_field(&dbf, &POPULATION_FIELDS);
    let mut reader = shapefile::Reader::new(ShapeReader::new(shp)?, dbf);

    let mut cities = Vec::new();
    for item in reader.iter_shapes_and_records() {
        let (shape, record) = item?;
        let (lon_deg, lat_deg) = match &shape {
            Shape::Point(p) => (p.x, p.y),
            Shape::PointM(p) => (p.x, p.y),
            Shape::PointZ(p) => (p.x, p.y),
            _ => continue,
        };
        let Some(name) = text_field(&record, name_field).map(|n| clean_city_name(&n)) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        cities.push(ParsedCity {
            name,
            lon_deg,
            lat_deg,
            population: population_field
                .and_then(|f| numeric_field(&record, f))
                .map_or(0, |p| p.clamp(0.0, f64::from(u32::MAX)) as u32),
        });
    }
    cities.sort_by(|a, b| b.population.cmp(&a.population).then_with(|| a.name.cmp(&b.name)));
    cities.shrink_to_fit();
    Ok(cities)
}

/// [`parse_cities`] over in-memory `.shp` and `.dbf` files.
pub fn parse_cities_bytes(shp_bytes: &[u8], dbf_bytes: &[u8]) -> Result<Vec<ParsedCity>, OverlayError> {
    parse_cities(Cursor::new(shp_bytes), Cursor::new(dbf_bytes))
}

/// Projects parsed cities and keeps those within `max_range_km` of the radar,
/// in input order (population order when the input came from [`parse_cities`]).
pub fn project_parsed_cities(cities: &[ParsedCity], projection: &RadarProjection) -> Vec<CityPoint> {
    let max2 = projection.max_range_km * projection.max_range_km;
    cities
        .iter()
        .filter(|c| projection.lat_band_contains(c.lat_deg))
        .filter_map(|c| {
            let (dx, dy) = projection.project(c.lon_deg, c.lat_deg);
            (dx * dx + dy * dy <= max2).then(|| CityPoint {
                name: c.name.clone(),
                dx_km: dx as f32,
                dy_km: dy as f32,
                population: c.population,
            })
        })
        .collect()
}

/// Reads Point shapes with their `.dbf` rows, projects them, and keeps those
/// within `max_range_km` of the radar, largest population first.
///
/// To project one file around several sites, [`parse_cities`] once and call
/// [`project_parsed_cities`] per site instead.
pub fn project_cities<S: Read + Seek, D: Read + Seek>(
    shp: S,
    dbf: D,
    projection: &RadarProjection,
) -> Result<Vec<CityPoint>, OverlayError> {
    Ok(project_parsed_cities(&parse_cities(shp, dbf)?, projection))
}

/// [`project_cities`] over in-memory `.shp` and `.dbf` files.
pub fn project_cities_bytes(
    shp_bytes: &[u8],
    dbf_bytes: &[u8],
    projection: &RadarProjection,
) -> Result<Vec<CityPoint>, OverlayError> {
    project_cities(Cursor::new(shp_bytes), Cursor::new(dbf_bytes), projection)
}

/// Strips whitespace and NOAA's trailing `_<digits>` disambiguator
/// (`Tampa_1` → `Tampa`), which is not part of the place name.
pub fn clean_city_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.rsplit_once('_') {
        Some((base, digits)) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            base.trim_end().to_owned()
        }
        _ => trimmed.to_owned(),
    }
}

fn find_field<'a, T: Read + Seek>(dbf: &dbase::Reader<T>, candidates: &[&'a str]) -> Option<&'a str> {
    candidates.iter().copied().find(|name| {
        dbf.fields().iter().any(|f| f.name().eq_ignore_ascii_case(name))
    })
}

fn get_field<'r>(record: &'r Record, name: &str) -> Option<&'r FieldValue> {
    record.get(name).or_else(|| {
        record
            .as_ref()
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    })
}

fn text_field(record: &Record, name: &str) -> Option<String> {
    match get_field(record, name)? {
        FieldValue::Character(Some(s)) | FieldValue::Memo(s) => Some(s.clone()),
        _ => None,
    }
}

fn numeric_field(record: &Record, name: &str) -> Option<f64> {
    match get_field(record, name)? {
        FieldValue::Numeric(v) => *v,
        FieldValue::Float(v) => v.map(f64::from),
        FieldValue::Double(v) => Some(*v),
        FieldValue::Integer(v) => Some(f64::from(*v)),
        FieldValue::Currency(v) => Some(*v),
        FieldValue::Character(Some(s)) => s.trim().parse().ok(),
        _ => None,
    }
}
