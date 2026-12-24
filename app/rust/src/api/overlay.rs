//! FFI surface for vector map overlays.
//!
//! Layers are projected around a radar site over the whole
//! [`MapExtent::Hemisphere`](darxen_core::overlay::MapExtent::Hemisphere),
//! so the map fills any view however far it is zoomed out, at several levels
//! of detail for wide views.

use darxen_core::{
    geo::LatLon,
    overlay::{self, parse_cities_bytes, ParsedCity, ParsedLayer, SegmentGrid, SegmentGridBuffers},
};
use flutter_rust_bridge::frb;

use crate::projection::hemisphere;

/// The levels of detail the app projects lines at: Douglas–Peucker
/// tolerances in km, full detail first (`DEFAULT_LOD_TOLERANCES_KM`).
#[frb(sync)]
pub fn default_lod_tolerances_km() -> Vec<f64> {
    overlay::DEFAULT_LOD_TOLERANCES_KM.to_vec()
}

/// A map layer parsed once and held on the Rust side.
///
/// Dart sends the asset bytes across FFI **once**; they are parsed here into
/// compact in-memory geometry (or city records) and dropped. Re-projecting for
/// a new radar site then sends only coordinates and skips parsing.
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
        let _span = darxen_perf::span("map", "parse_shapefile").with("bytes", shp_bytes.len()).with("cities", dbf_bytes.is_some());
        let layer = match dbf_bytes {
            None => ParsedSource::Lines(ParsedLayer::parse_bytes(&shp_bytes).map_err(|e| e.to_string())?),
            Some(dbf) => {
                ParsedSource::Cities(parse_cities_bytes(&shp_bytes, &dbf).map_err(|e| e.to_string())?)
            }
        };
        Ok(ShapefileSource { layer })
    }

    /// Projects the lines and polygon outlines around a radar site at one
    /// level of detail, simplified to `tolerance_km` (0 = full detail; see
    /// [`default_lod_tolerances_km`]), and buckets them into cells of
    /// `cell_km`.
    pub fn project_lines(
        &self,
        site_lat: f64,
        site_lon: f64,
        tolerance_km: f64,
        cell_km: f64,
    ) -> Result<LineGrid, String> {
        let ParsedSource::Lines(layer) = &self.layer else {
            return Err("this source is a city point layer, not lines".into());
        };
        let mut span = darxen_perf::span("map", "project_lines").with("tolerance_km", tolerance_km);
        let projection = hemisphere(LatLon::new(site_lat, site_lon))?;
        let lines = layer.project_lod(&projection, &[tolerance_km]).pop().unwrap_or_default();
        let SegmentGridBuffers { cells, starts, coords } = SegmentGrid::new(&lines.coords, cell_km).into_buffers();
        span.arg("floats", coords.len());
        Ok(LineGrid { cells, starts, coords })
    }

    /// Projects the cities around a radar site, largest population first.
    // Tens of thousands of small objects: SSE makes them 3× faster than DCO.
    #[frb(serialize)]
    pub fn project_cities(&self, site_lat: f64, site_lon: f64) -> Result<Vec<CityPoint>, String> {
        let ParsedSource::Cities(cities) = &self.layer else {
            return Err("this source has no .dbf attribute table".into());
        };
        let _span = darxen_perf::span("map", "project_cities");
        let projection = hemisphere(LatLon::new(site_lat, site_lon))?;
        Ok(overlay::project_cities(cities, &projection).into_iter().map(CityPoint::from).collect())
    }
}

impl ShapefileSource {
    /// Cities over [`CITY_SEARCH_MIN_POPULATION`] whose name starts with
    /// `prefix` (any case), largest first, at most `limit`.
    #[frb(sync)]
    pub fn find_cities(&self, prefix: String, limit: u32) -> Vec<CityMatch> {
        let ParsedSource::Cities(cities) = &self.layer else { return Vec::new() };
        let prefix = prefix.trim().to_lowercase();
        if prefix.is_empty() {
            return Vec::new();
        }
        // Already sorted largest first.
        cities
            .iter()
            .filter(|c| c.population > CITY_SEARCH_MIN_POPULATION && c.name.to_lowercase().starts_with(&prefix))
            .take(limit as usize)
            .map(|c| CityMatch { name: c.name.clone(), lat_deg: c.lat_deg, lon_deg: c.lon_deg, population: c.population })
            .collect()
    }
}

/// Smaller places are left out of the city search.
pub const CITY_SEARCH_MIN_POPULATION: u32 = 10_000;

/// A city found by [`ShapefileSource::find_cities`].
#[derive(Debug, Clone, PartialEq)]
pub struct CityMatch {
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub population: u32,
}

/// One layer at one level of detail, in km from the radar (x east, y
/// **north**), bucketed by location: see [`SegmentGridBuffers`].
pub struct LineGrid {
    /// The populated cells' keys, ascending.
    pub cells: Vec<u32>,
    /// Where each cell starts in `coords`, then the length of `coords`.
    pub starts: Vec<u32>,
    /// `[x1, y1, x2, y2, …]`, cell by cell.
    pub coords: Vec<f32>,
}

/// A populated place projected around a radar site (km, x east, y north).
pub struct CityPoint {
    pub name: String,
    pub dx_km: f32,
    pub dy_km: f32,
    pub population: u32,
}

impl From<overlay::CityPoint> for CityPoint {
    fn from(c: overlay::CityPoint) -> Self {
        CityPoint { name: c.name, dx_km: c.dx_km, dy_km: c.dy_km, population: c.population }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../assets/shapefiles/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn states_project_at_every_level_across_the_country() {
        let states = ShapefileSource::new(asset("states.shp"), None).unwrap();
        let levels: Vec<_> = default_lod_tolerances_km()
            .into_iter()
            .map(|t| states.project_lines(27.705, -82.402, t, 20.0).unwrap().coords)
            .collect();
        assert_eq!(levels.len(), 8);
        assert!(levels.iter().all(|l| l.len() % 4 == 0));
        let counts: Vec<_> = levels.iter().map(|l| l.len() / 4).collect();
        assert!(counts.windows(2).all(|w| w[0] > w[1]), "{counts:?}");
        // Washington state, ~4,000 km away, is on the map.
        let far = levels[0].as_chunks::<2>().0.iter().map(|p| p[0].hypot(p[1])).fold(0f32, f32::max);
        assert!(far > 4000.0, "{far}");

        let new_york = states.project_lines(40.866, -72.864, 0.0, 20.0).unwrap();
        assert_ne!(new_york.coords, levels[0], "projected around each site");
        assert!(states.project_lines(95.0, 0.0, 0.0, 20.0).is_err());
        assert!(states.project_cities(27.705, -82.402).is_err(), "no .dbf");
    }

    #[test]
    fn cities_cover_the_country() {
        let source = ShapefileSource::new(asset("cities.shp"), Some(asset("cities.dbf"))).unwrap();
        let cities = source.project_cities(27.705, -82.402).unwrap();
        let names: Vec<_> = cities.iter().take(3).map(|c| c.name.as_str()).collect();
        assert_eq!(names[0], "New York", "largest anywhere: {names:?}");
        assert!(cities.windows(2).all(|w| w[0].population >= w[1].population));
        assert!(cities.iter().any(|c| c.name == "Seattle"));
        assert!(source.project_lines(27.705, -82.402, 0.0, 20.0).is_err(), "point layer");
    }

    #[test]
    fn cities_are_found_by_prefix_largest_first() {
        let source = ShapefileSource::new(asset("cities.shp"), Some(asset("cities.dbf"))).unwrap();
        let springfields = source.find_cities("springf".into(), 10);
        assert!(springfields.len() >= 3, "{springfields:?}");
        assert!(springfields.iter().all(|c| c.name.starts_with("Springfield") && c.population > 10_000));
        assert!(springfields.windows(2).all(|w| w[0].population >= w[1].population));
        assert_eq!(source.find_cities("TAMPA".into(), 5)[0].name, "Tampa");
        assert!(source.find_cities("  ".into(), 5).is_empty());
        let lines = ShapefileSource::new(asset("states.shp"), None).unwrap();
        assert!(lines.find_cities("tampa".into(), 5).is_empty());
    }

    #[test]
    fn errors_are_strings() {
        assert!(ShapefileSource::new(vec![0; 200], None).err().unwrap().starts_with("shapefile"));
    }
}
