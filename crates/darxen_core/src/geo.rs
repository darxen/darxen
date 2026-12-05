//! Positions on the Earth.

/// Earth's radius for great-circle distances, km (a sphere).
pub const EARTH_RADIUS_KM: f64 = 6371.0;

/// A WGS84 position, degrees.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LatLon {
    pub lat_deg: f64,
    /// Negative west.
    pub lon_deg: f64,
}

impl LatLon {
    pub const fn new(lat_deg: f64, lon_deg: f64) -> LatLon {
        LatLon { lat_deg, lon_deg }
    }

    /// Great-circle (haversine) distance to `other` on a sphere of
    /// [`EARTH_RADIUS_KM`].
    pub fn distance_km(self, other: LatLon) -> f64 {
        let (p1, p2) = (self.lat_deg.to_radians(), other.lat_deg.to_radians());
        let dp = p2 - p1;
        let dl = (other.lon_deg - self.lon_deg).to_radians();
        let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
        2.0 * EARTH_RADIUS_KM * a.sqrt().min(1.0).asin()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haversine_matches_a_known_distance() {
        // One degree of latitude ≈ 111.19 km on this sphere.
        assert!((LatLon::new(27.0, -82.0).distance_km(LatLon::new(28.0, -82.0)) - 111.19).abs() < 0.01);
    }
}
