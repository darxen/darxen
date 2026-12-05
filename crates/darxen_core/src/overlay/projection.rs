//! The radar-centred map projection shared by every overlay layer.

use shapefile::record::{traits::HasXY, GenericBBox};

use super::{LineSegments, OverlayError};
use crate::geo::LatLon;

/// Mean Earth radius (IUGG), kilometres.
pub const EARTH_RADIUS_KM: f64 = 6_371.008_8;

/// How far from the site a [`RadarProjection`] keeps geometry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MapExtent {
    /// Segments passing within this many km of the site.
    Range(f64),
    /// Everything within a central angle of 90° (about 10,000 km): the whole
    /// map for a CONUS site. Past that the azimuthal equidistant projection
    /// smears toward the antipode, so a remote site (PGUA, Guam) loses the far
    /// side of the world rather than drawing it distorted.
    Hemisphere,
}

impl MapExtent {
    /// The culling radius in km ([`Hemisphere`](Self::Hemisphere): a quarter
    /// great circle).
    pub fn radius_km(self) -> f64 {
        match self {
            MapExtent::Range(km) => km,
            MapExtent::Hemisphere => EARTH_RADIUS_KM * std::f64::consts::FRAC_PI_2,
        }
    }
}

/// Azimuthal equidistant projection centred on a radar site, with culling.
#[derive(Debug, Clone, Copy)]
pub struct RadarProjection {
    lat0: f64,
    lon0_deg: f64,
    sin_lat0: f64,
    cos_lat0: f64,
    extent: MapExtent,
    radius_km: f64,
    /// Conservative geographic culling box: (lat_min, lat_max, half lon span).
    lat_min_deg: f64,
    lat_max_deg: f64,
    lon_half_span_deg: Option<f64>,
}

impl RadarProjection {
    /// Creates a projection for a site at (`lat_deg`, `lon_deg`) that keeps
    /// geometry within `extent` of it.
    pub fn new(lat_deg: f64, lon_deg: f64, extent: MapExtent) -> Result<Self, OverlayError> {
        if !(lat_deg.is_finite() && (-90.0..=90.0).contains(&lat_deg)) {
            return Err(OverlayError::InvalidParameters("site latitude must be in [-90, 90]"));
        }
        if !(lon_deg.is_finite() && (-180.0..=180.0).contains(&lon_deg)) {
            return Err(OverlayError::InvalidParameters("site longitude must be in [-180, 180]"));
        }
        let radius_km = extent.radius_km();
        if !(radius_km.is_finite() && radius_km > 0.0) {
            return Err(OverlayError::InvalidParameters("max range must be positive"));
        }

        let lat0 = lat_deg.to_radians();
        // Any point within range lies within this angular distance of the site.
        let reach_deg = (radius_km / EARTH_RADIUS_KM).to_degrees();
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
            extent,
            radius_km,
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

    /// The inverse of [`project`](Self::project): radar-relative km back to
    /// a position, longitude in [−180, 180]. The site at ρ = 0.
    pub fn unproject(&self, dx_km: f64, dy_km: f64) -> LatLon {
        let rho = dx_km.hypot(dy_km);
        if rho == 0.0 {
            return LatLon::new(self.lat0.to_degrees(), self.lon0_deg);
        }
        let c = rho / EARTH_RADIUS_KM;
        let theta = dx_km.atan2(dy_km);
        let (sin_c, cos_c) = c.sin_cos();
        let lat = (self.sin_lat0 * cos_c + self.cos_lat0 * sin_c * theta.cos()).clamp(-1.0, 1.0).asin();
        let dlon = (theta.sin() * sin_c * self.cos_lat0).atan2(cos_c - self.sin_lat0 * lat.sin());
        let lon = (self.lon0_deg + dlon.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
        LatLon::new(lat.to_degrees(), lon)
    }

    /// How far from the site geometry is kept.
    pub fn extent(&self) -> MapExtent {
        self.extent
    }

    /// Distance beyond which segments and points are culled.
    pub fn radius_km(&self) -> f64 {
        self.radius_km
    }

    /// True if a geographic bounding box may contain points within range.
    /// Conservative: never rejects a box that could matter.
    pub(super) fn may_intersect(&self, lon_min: f64, lat_min: f64, lon_max: f64, lat_max: f64) -> bool {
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
    pub(super) fn lat_band_contains(&self, lat_deg: f64) -> bool {
        (self.lat_min_deg..=self.lat_max_deg).contains(&lat_deg)
    }

    /// True if the segment a→b (km) passes within the extent: its nearest
    /// point within [`radius_km`](Self::radius_km) for a
    /// [`Range`](MapExtent::Range), both ends inside the
    /// [`Hemisphere`](MapExtent::Hemisphere) (a segment reaching past it is
    /// smeared by the projection, so it is dropped).
    pub(super) fn segment_in_range(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        let r2 = self.radius_km * self.radius_km;
        if self.extent == MapExtent::Hemisphere {
            return a.0 * a.0 + a.1 * a.1 <= r2 && b.0 * b.0 + b.1 * b.1 <= r2;
        }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (-(a.0 * dx + a.1 * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (px, py) = (a.0 + t * dx, a.1 + t * dy);
        px * px + py * py <= r2
    }

    /// True if a projected point lies within the extent.
    pub(super) fn point_in_range(&self, p: (f64, f64)) -> bool {
        p.0 * p.0 + p.1 * p.1 <= self.radius_km * self.radius_km
    }

    /// Projects a vertex run and appends its in-range segments to `out`.
    /// Consecutive vertices form segments; no segment joins separate runs.
    #[cfg(test)]
    pub(super) fn append_line<P: HasXY>(&self, points: &[P], out: &mut LineSegments) {
        let projected: Vec<_> = points.iter().map(|p| self.project(p.x(), p.y())).collect();
        self.append_projected(&projected, out);
    }

    /// Appends the in-range segments of an already projected vertex run.
    pub(super) fn append_projected(&self, points: &[(f64, f64)], out: &mut LineSegments) {
        let mut previous: Option<(f64, f64)> = None;
        for &current in points {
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

    pub(super) fn bbox_may_intersect<P: HasXY>(&self, bbox: &GenericBBox<P>) -> bool {
        self.may_intersect(bbox.min.x(), bbox.min.y(), bbox.max.x(), bbox.max.y())
    }
}

#[cfg(test)]
mod tests {
    use shapefile::Point;

    use super::*;

    #[test]
    fn segments_are_culled_against_the_range_circle() {
        let (lat0, lon0) = (27.705, -82.402);
        let p = RadarProjection::new(lat0, lon0, MapExtent::Range(100.0)).unwrap();
        let deg = (100.0 / EARTH_RADIUS_KM).to_degrees(); // 100 km of latitude
        let mut out = LineSegments::default();

        // Entirely north of the circle: dropped.
        p.append_line(&[Point::new(lon0 - 1.0, lat0 + 2.0 * deg), Point::new(lon0 + 1.0, lat0 + 2.0 * deg)], &mut out);
        assert_eq!((out.stats.segments, out.stats.segments_culled), (0, 1));

        // A chord through the circle with both endpoints outside it: kept.
        p.append_line(&[Point::new(lon0 - 3.0, lat0), Point::new(lon0 + 3.0, lat0)], &mut out);
        assert_eq!((out.stats.segments, out.stats.segments_culled), (1, 1));

        // One endpoint inside: kept.
        p.append_line(&[Point::new(lon0, lat0), Point::new(lon0, lat0 + 3.0 * deg)], &mut out);
        assert_eq!(out.segment_count(), 2);
    }

    #[test]
    fn hemisphere_keeps_a_continent_and_drops_the_far_side() {
        let p = RadarProjection::new(27.705, -82.402, MapExtent::Hemisphere).unwrap();
        let mut out = LineSegments::default();
        // Seattle area, ~4,000 km away: kept.
        p.append_line(&[Point::new(-122.3, 47.6), Point::new(-122.0, 47.8)], &mut out);
        assert_eq!(out.stats.segments, 1);
        // Western Australia, past 90°: dropped.
        p.append_line(&[Point::new(115.0, -32.0), Point::new(116.0, -31.0)], &mut out);
        assert_eq!((out.stats.segments, out.stats.segments_culled), (1, 1));
        assert!((p.radius_km() - 10_007.5).abs() < 1.0);
    }
}
