//! The map projection the overlay, site and warning calls share.

use darxen_core::{
    geo::LatLon,
    overlay::{MapExtent, RadarProjection},
};

/// The projection around the radar at `site` over the whole
/// [`MapExtent::Hemisphere`], as the app draws its maps.
pub(crate) fn hemisphere(site: LatLon) -> Result<RadarProjection, String> {
    RadarProjection::new(site.lat_deg, site.lon_deg, MapExtent::Hemisphere).map_err(|e| e.to_string())
}
