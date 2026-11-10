//! FFI surface for vector map overlays.

use darxen_core::{
    parse_cities_bytes, project_cities_bytes, project_parsed_cities, project_shapefile_bytes,
    LineSegments, ParsedCity, ParsedLayer, RadarProjection,
};
use flutter_rust_bridge::frb;

/// Map overlay lines projected around a radar site.
///
/// `segments` is `[x1, y1, x2, y2, …]` in kilometres from the radar, x east and
/// y **north** (flip y for screen space). It arrives in Dart as a `Float32List`
/// that can go straight to `Canvas.drawRawPoints(PointMode.lines, …)`.
pub struct OverlayLines {
    /// Independent segments, 4 floats each.
    pub segments: Vec<f32>,
    /// `segments.len() / 4`.
    pub segment_count: u32,
    /// Shapes skipped without projecting because they lie entirely out of range.
    pub shapes_culled: u32,
}

/// Projects the lines and polygon outlines of a `.shp` file around a radar site,
/// keeping only segments that pass within `max_range_km` of it.
///
/// Takes the file's bytes so Dart can feed it from bundled assets or disk alike.
pub fn project_overlay(
    shp_bytes: Vec<u8>,
    site_lat: f64,
    site_lon: f64,
    max_range_km: f64,
) -> Result<OverlayLines, String> {
    lines(&shp_bytes, site_lat, site_lon, max_range_km)
}

fn lines(shp: &[u8], site_lat: f64, site_lon: f64, max_range_km: f64) -> Result<OverlayLines, String> {
    let projection = projection(site_lat, site_lon, max_range_km)?;
    project_shapefile_bytes(shp, &projection)
        .map(overlay_lines)
        .map_err(|e| e.to_string())
}

fn projection(site_lat: f64, site_lon: f64, max_range_km: f64) -> Result<RadarProjection, String> {
    RadarProjection::new(site_lat, site_lon, max_range_km).map_err(|e| e.to_string())
}

fn overlay_lines(lines: LineSegments) -> OverlayLines {
    OverlayLines {
        segment_count: lines.segment_count() as u32,
        shapes_culled: lines.stats.shapes_culled as u32,
        segments: lines.coords,
    }
}

/// A map layer parsed once and held on the Rust side.
///
/// Dart sends the asset bytes across FFI **once**; they are parsed here into
/// compact in-memory geometry (or city records) and dropped. Re-projecting for
/// a new radar scan or site then sends only coordinates and skips parsing.
#[frb(opaque)]
pub struct ShapefileSource {
    layer: ParsedSource,
}

enum ParsedSource {
    Lines(ParsedLayer),
    Cities(Vec<ParsedCity>),
}

impl ShapefileSource {
    /// Parses a `.shp` file as a line/polygon layer or, when `dbf_bytes` is
    /// given, as a city point layer with its attribute table.
    pub fn new(shp_bytes: Vec<u8>, dbf_bytes: Option<Vec<u8>>) -> Result<ShapefileSource, String> {
        let layer = match dbf_bytes {
            None => ParsedSource::Lines(ParsedLayer::parse_bytes(&shp_bytes).map_err(|e| e.to_string())?),
            Some(dbf) => {
                ParsedSource::Cities(parse_cities_bytes(&shp_bytes, &dbf).map_err(|e| e.to_string())?)
            }
        };
        Ok(ShapefileSource { layer })
    }

    /// Like [`project_overlay`], without re-sending or re-parsing the file.
    pub fn project_lines(
        &self,
        site_lat: f64,
        site_lon: f64,
        max_range_km: f64,
    ) -> Result<OverlayLines, String> {
        let ParsedSource::Lines(layer) = &self.layer else {
            return Err("this source is a city point layer, not lines".into());
        };
        let projection = projection(site_lat, site_lon, max_range_km)?;
        Ok(overlay_lines(layer.project(&projection)))
    }

    /// Like [`project_cities`], without re-sending or re-parsing the files.
    pub fn project_cities(
        &self,
        site_lat: f64,
        site_lon: f64,
        max_range_km: f32,
    ) -> Result<Vec<CityPoint>, String> {
        let ParsedSource::Cities(cities) = &self.layer else {
            return Err("this source has no .dbf attribute table".into());
        };
        let projection = projection(site_lat, site_lon, f64::from(max_range_km))?;
        Ok(project_parsed_cities(cities, &projection).into_iter().map(CityPoint::from).collect())
    }
}

/// A populated place projected around a radar site (km, x east, y north).
pub struct CityPoint {
    pub name: String,
    pub dx_km: f32,
    pub dy_km: f32,
    pub population: u32,
}

/// Reads city points from a `.shp` + `.dbf` pair and projects those within
/// `max_range_km` of the site, largest population first.
pub fn project_cities(
    shp_bytes: Vec<u8>,
    dbf_bytes: Vec<u8>,
    site_lat: f64,
    site_lon: f64,
    max_range_km: f32,
) -> Result<Vec<CityPoint>, String> {
    cities(&shp_bytes, &dbf_bytes, site_lat, site_lon, max_range_km)
}

fn cities(
    shp: &[u8],
    dbf: &[u8],
    site_lat: f64,
    site_lon: f64,
    max_range_km: f32,
) -> Result<Vec<CityPoint>, String> {
    let projection = projection(site_lat, site_lon, f64::from(max_range_km))?;
    let cities = project_cities_bytes(shp, dbf, &projection).map_err(|e| e.to_string())?;
    Ok(cities.into_iter().map(CityPoint::from).collect())
}

impl From<darxen_core::CityPoint> for CityPoint {
    fn from(c: darxen_core::CityPoint) -> Self {
        CityPoint { name: c.name, dx_km: c.dx_km, dy_km: c.dy_km, population: c.population }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_overlay_around_ktbw() {
        let shp = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/darxen_core/tests/fixtures/states.shp"
        ))
        .unwrap();
        let lines = project_overlay(shp, 27.705, -82.402, 460.0).unwrap();
        assert!(lines.segment_count > 500);
        assert_eq!(lines.segments.len(), lines.segment_count as usize * 4);
        assert!(lines.shapes_culled > 0);
    }

    #[test]
    fn bundled_cities_around_ktbw() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/shapefiles");
        let shp = std::fs::read(format!("{dir}/cities.shp")).unwrap();
        let dbf = std::fs::read(format!("{dir}/cities.dbf")).unwrap();
        let cities = project_cities(shp, dbf, 27.705, -82.402, 460.0).unwrap();

        let names: Vec<_> = cities.iter().take(4).map(|c| c.name.as_str()).collect();
        assert_eq!(names[0], "Jacksonville", "largest in range: {names:?}");
        assert!(names.contains(&"Miami") && names.contains(&"Tampa"), "{names:?}");
        assert!(cities.windows(2).all(|w| w[0].population >= w[1].population));
        assert!(cities.iter().all(|c| c.dx_km.hypot(c.dy_km) <= 460.0));
        assert!(cities.len() > 1000, "small towns are kept for high zoom: {}", cities.len());
    }

    #[test]
    fn source_projects_like_the_free_functions() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/shapefiles");
        let shp = std::fs::read(format!("{dir}/cities.shp")).unwrap();
        let dbf = std::fs::read(format!("{dir}/cities.dbf")).unwrap();
        let source = ShapefileSource::new(shp.clone(), Some(dbf.clone())).unwrap();
        let a = source.project_cities(27.705, -82.402, 300.0).unwrap();
        let b = project_cities(shp, dbf, 27.705, -82.402, 300.0).unwrap();
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(&b).all(|(x, y)| x.name == y.name && x.dx_km == y.dx_km));

        let states = std::fs::read(format!("{dir}/states.shp")).unwrap();
        let lines = ShapefileSource::new(states.clone(), None).unwrap();
        assert_eq!(
            lines.project_lines(27.705, -82.402, 460.0).unwrap().segments,
            project_overlay(states, 27.705, -82.402, 460.0).unwrap().segments
        );
        assert!(lines.project_cities(27.705, -82.402, 460.0).is_err(), "no .dbf");
        assert!(source.project_lines(27.705, -82.402, 460.0).is_err(), "point layer");
    }

    #[test]
    fn source_parses_eagerly_and_reprojects_per_site() {
        assert!(ShapefileSource::new(vec![0; 200], None).err().unwrap().starts_with("shapefile"));

        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/shapefiles");
        let states = ShapefileSource::new(std::fs::read(format!("{dir}/states.shp")).unwrap(), None).unwrap();
        let tampa = states.project_lines(27.705, -82.402, 460.0).unwrap();
        let new_york = states.project_lines(40.866, -72.864, 460.0).unwrap();
        assert!(tampa.segment_count > 500 && new_york.segment_count > 500);
        assert_ne!(tampa.segments, new_york.segments);
        assert!(states.project_lines(95.0, 0.0, 460.0).is_err());
    }

    #[test]
    fn errors_are_strings() {
        assert!(project_overlay(vec![0; 200], 27.705, -82.402, 460.0)
            .err()
            .unwrap()
            .starts_with("shapefile"));
        assert!(project_overlay(vec![], 95.0, 0.0, 460.0).is_err());
    }
}
