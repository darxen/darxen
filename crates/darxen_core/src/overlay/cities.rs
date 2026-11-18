//! City point layers: Point geometry plus `.dbf` name and population.

use std::io::{Cursor, Read, Seek};

use shapefile::{
    dbase::{self, FieldValue, Record},
    Shape, ShapeReader,
};

use super::{OverlayError, RadarProjection};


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
/// placement; [`project_cities`] keeps that order.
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
pub fn project_cities(cities: &[ParsedCity], projection: &RadarProjection) -> Vec<CityPoint> {
    let max2 = projection.max_range_km().powi(2);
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
