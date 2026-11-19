//! FFI surface for vector map overlays.
//!
//! Layers are projected around a radar site over the whole
//! [`MapExtent::Hemisphere`], so the map fills any view however far it is
//! zoomed out, at several levels of detail for wide views.

use darxen_core::overlay::{self, parse_cities_bytes, MapExtent, ParsedCity, ParsedLayer, RadarProjection};
use flutter_rust_bridge::frb;

/// The levels of detail the app projects lines at: Douglas–Peucker
/// tolerances in km, full detail first (`DEFAULT_LOD_TOLERANCES_KM`).
#[frb(sync)]
pub fn default_lod_tolerances_km() -> Vec<f64> {
    overlay::DEFAULT_LOD_TOLERANCES_KM.to_vec()
}

fn hemisphere(site_lat: f64, site_lon: f64) -> Result<RadarProjection, String> {
    RadarProjection::new(site_lat, site_lon, MapExtent::Hemisphere).map_err(|e| e.to_string())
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
        let layer = match dbf_bytes {
            None => ParsedSource::Lines(ParsedLayer::parse_bytes(&shp_bytes).map_err(|e| e.to_string())?),
            Some(dbf) => {
                ParsedSource::Cities(parse_cities_bytes(&shp_bytes, &dbf).map_err(|e| e.to_string())?)
            }
        };
        Ok(ShapefileSource { layer })
    }

    /// Projects the lines and polygon outlines around a radar site, once per
    /// tolerance in `tolerances_km` (0 = full detail; see
    /// [`default_lod_tolerances_km`]).
    ///
    /// Each level is `[x1, y1, x2, y2, …]` in km from the radar, x east and y
    /// **north** (flip y for screen space): a `Float32List` that can go
    /// straight to `Canvas.drawRawPoints(PointMode.lines, …)`.
    pub fn project_lines_lod(
        &self,
        site_lat: f64,
        site_lon: f64,
        tolerances_km: Vec<f64>,
    ) -> Result<Vec<Vec<f32>>, String> {
        let ParsedSource::Lines(layer) = &self.layer else {
            return Err("this source is a city point layer, not lines".into());
        };
        let projection = hemisphere(site_lat, site_lon)?;
        Ok(layer.project_lod(&projection, &tolerances_km).into_iter().map(|l| l.coords).collect())
    }

    /// Projects the cities around a radar site, largest population first.
    pub fn project_cities(&self, site_lat: f64, site_lon: f64) -> Result<Vec<CityPoint>, String> {
        let ParsedSource::Cities(cities) = &self.layer else {
            return Err("this source has no .dbf attribute table".into());
        };
        let projection = hemisphere(site_lat, site_lon)?;
        Ok(overlay::project_cities(cities, &projection).into_iter().map(CityPoint::from).collect())
    }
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
        let levels = states.project_lines_lod(27.705, -82.402, default_lod_tolerances_km()).unwrap();
        assert_eq!(levels.len(), 4);
        assert!(levels.iter().all(|l| l.len() % 4 == 0));
        let counts: Vec<_> = levels.iter().map(|l| l.len() / 4).collect();
        assert!(counts.windows(2).all(|w| w[0] > w[1]), "{counts:?}");
        // Washington state, ~4,000 km away, is on the map.
        let far = levels[0].as_chunks::<2>().0.iter().map(|p| p[0].hypot(p[1])).fold(0f32, f32::max);
        assert!(far > 4000.0, "{far}");

        let new_york = states.project_lines_lod(40.866, -72.864, vec![0.0]).unwrap();
        assert_ne!(new_york[0], levels[0], "projected around each site");
        assert!(states.project_lines_lod(95.0, 0.0, vec![0.0]).is_err());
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
        assert!(source.project_lines_lod(27.705, -82.402, vec![0.0]).is_err(), "point layer");
    }

    #[test]
    fn errors_are_strings() {
        assert!(ShapefileSource::new(vec![0; 200], None).err().unwrap().starts_with("shapefile"));
    }
}
