//! Vector map overlays: ESRI Shapefiles → radar-centred kilometre geometry.
//!
//! Geometry is read with the [`shapefile`] crate and projected with
//! [`RadarProjection`], a spherical **azimuthal equidistant** projection
//! centred on the radar: distance from the origin is the great-circle
//! distance to the site and the direction is the true bearing. That is exactly
//! the (range, azimuth) frame the radar renderer uses, so overlays and radials
//! line up at every range. (A plain equirectangular projection drifts by
//! kilometres at 460 km range.)
//!
//! A [`MapExtent`] bounds what is kept: a range around the site, or the
//! whole [`MapExtent::Hemisphere`] for a map that fills any view.
//! [`RadarProjection::unproject`] maps km back to latitude and longitude.
//!
//! Layers are parsed once and projected around any number of sites:
//!
//! * lines and polygon outlines: [`ParsedLayer::parse`], then
//!   [`ParsedLayer::project`] (or [`ParsedLayer::project_lod`] for several
//!   simplified levels of detail) into [`LineSegments`], a flat
//!   `[x1, y1, x2, y2, …]` buffer in kilometres, x east and y **north** (flip y
//!   for screen space), ready for batched line drawing;
//! * cities: [`parse_cities`], then [`project_cities`] into [`CityPoint`]s.

mod cities;
mod grid;
mod lines;
mod projection;

use shapefile::dbase;
use thiserror::Error;

pub use cities::{clean_city_name, parse_cities, parse_cities_bytes, project_cities, CityPoint, ParsedCity};
pub use grid::{SegmentGrid, SegmentGridBuffers};
pub use lines::{LineSegments, OverlayStats, ParsedLayer, DEFAULT_LOD_TOLERANCES_KM};
pub use projection::{MapExtent, RadarProjection, EARTH_RADIUS_KM};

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
