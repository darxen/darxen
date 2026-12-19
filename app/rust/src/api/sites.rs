//! FFI surface for the radar site table: the sites themselves, where they
//! fall on the map around the current radar, and the `live://` URI that
//! switches to one.

use darxen_core::{
    geo::LatLon,
    radar::product_info::Network,
    sites,
};
use darxen_fetch::{catalog, ProductSpec};
use flutter_rust_bridge::frb;

use crate::projection::hemisphere;

/// Which network a site belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteNetwork {
    /// WSR-88D (NEXRAD).
    Wsr88d,
    /// Terminal Doppler Weather Radar.
    Tdwr,
}

impl From<Network> for SiteNetwork {
    fn from(n: Network) -> Self {
        match n {
            Network::Wsr88d => SiteNetwork::Wsr88d,
            Network::Tdwr => SiteNetwork::Tdwr,
        }
    }
}

/// One radar site, as [`darxen_core::sites::RadarSite`].
#[derive(Debug, Clone, PartialEq)]
pub struct RadarSiteInfo {
    /// Upper case: `KTBW`.
    pub icao: String,
    pub network: SiteNetwork,
    /// Title case: `Tampa`.
    pub name: String,
    /// Two letters, empty outside the US.
    pub state: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub elevation_ft: f64,
}

/// A geographic position, degrees (WGS84, longitude negative west).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoPoint {
    pub lat_deg: f64,
    pub lon_deg: f64,
}

/// Every site, sorted by ICAO id. The order is the index every other call
/// here uses; Dart reads it once and keeps it.
#[frb(sync)]
pub fn radar_sites() -> Vec<RadarSiteInfo> {
    sites::all()
        .iter()
        .map(|s| RadarSiteInfo {
            icao: s.icao.clone(),
            network: s.network.into(),
            name: s.name.clone(),
            state: s.state.clone(),
            lat_deg: s.lat_deg,
            lon_deg: s.lon_deg,
            elevation_ft: s.elevation_ft,
        })
        .collect()
}

/// Every site projected around the radar at (`site_lat`, `site_lon`):
/// `[dx, dy]` km per site in [`radar_sites`] order, x east and y north.
/// Sites past the map's hemisphere are `NaN`.
#[frb(sync)]
pub fn project_sites(site_lat: f64, site_lon: f64) -> Result<Vec<f32>, String> {
    let projection = hemisphere(LatLon::new(site_lat, site_lon))?;
    let radius = projection.radius_km();
    Ok(sites::all()
        .iter()
        .flat_map(|s| {
            let (x, y) = projection.project(s.lon_deg, s.lat_deg);
            if x.hypot(y) <= radius { [x as f32, y as f32] } else { [f32::NAN; 2] }
        })
        .collect())
}

/// The position `x_km` east and `y_km` north of the radar at
/// (`site_lat`, `site_lon`) on the map's projection.
#[frb(sync)]
pub fn unproject(site_lat: f64, site_lon: f64, x_km: f64, y_km: f64) -> Result<GeoPoint, String> {
    let at = hemisphere(LatLon::new(site_lat, site_lon))?.unproject(x_km, y_km);
    Ok(GeoPoint { lat_deg: at.lat_deg, lon_deg: at.lon_deg })
}

/// Where (`lat`, `lon`) falls on the map around the radar at
/// (`site_lat`, `site_lon`): km east and north of it.
#[frb(sync)]
pub fn project_point(site_lat: f64, site_lon: f64, lat: f64, lon: f64) -> Result<(f64, f64), String> {
    Ok(hemisphere(LatLon::new(site_lat, site_lon))?.project(lon, lat))
}

/// The index in [`radar_sites`] of the site closest to (`lat`, `lon`)
/// within `max_km`.
#[frb(sync)]
pub fn nearest_site(lat: f64, lon: f64, max_km: f64) -> Option<u32> {
    let site = sites::nearest(LatLon::new(lat, lon), max_km)?.site;
    sites::all().iter().position(|s| std::ptr::eq(s, site)).map(|i| i as u32)
}

/// The index in [`radar_sites`] of `site`.
fn index_of(site: &sites::RadarSite) -> u32 {
    sites::all().iter().position(|s| std::ptr::eq(s, site)).expect("a site from the table") as u32
}

/// The radar to pick automatically for (`lat`, `lon`), as an index in
/// [`radar_sites`]: the nearest WSR-88D unless a TDWR is more than 150 km
/// closer.
#[frb(sync)]
pub fn nearest_site_preferring(lat: f64, lon: f64) -> Option<u32> {
    sites::nearest_preferring(LatLon::new(lat, lon)).map(|n| index_of(n.site))
}

/// Why a site matched a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteMatchReason {
    Icao,
    Name,
    State,
    Zip,
    City,
    Nearby,
}

/// One [`search_sites`] result.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteMatchInfo {
    /// Index in [`radar_sites`].
    pub index: u32,
    pub reason: SiteMatchReason,
    /// The ZIP code (or city) for those reasons, else empty.
    pub detail: String,
    /// From the ZIP centroid for a ZIP match, else from the given position.
    pub distance_km: Option<f64>,
}

/// Radar sites for what someone typed (an id, a place name, a two-letter
/// state, a ZIP code; or empty with a position for the nearest), at most
/// `limit`, best first. See `darxen_core::sites::search`.
#[frb(sync)]
pub fn search_sites(query: String, near_lat: Option<f64>, near_lon: Option<f64>, limit: u32) -> Vec<SiteMatchInfo> {
    let near = near_lat.zip(near_lon).map(|(lat, lon)| LatLon::new(lat, lon));
    sites::search(&query, near, limit as usize)
        .into_iter()
        .map(|m| {
            let (reason, detail) = match m.reason {
                sites::MatchReason::Icao => (SiteMatchReason::Icao, String::new()),
                sites::MatchReason::Name => (SiteMatchReason::Name, String::new()),
                sites::MatchReason::State => (SiteMatchReason::State, String::new()),
                sites::MatchReason::Zip(zip) => (SiteMatchReason::Zip, zip),
                sites::MatchReason::City(city) => (SiteMatchReason::City, city),
                sites::MatchReason::Nearby => (SiteMatchReason::Nearby, String::new()),
            };
            SiteMatchInfo { index: index_of(m.site), reason, detail, distance_km: m.distance_km }
        })
        .collect()
}

/// The centroid of ZIP code `zip`, if it is one.
#[frb(sync)]
pub fn zip_centroid(zip: String) -> Option<GeoPoint> {
    darxen_core::zip::centroid(&zip).map(|c| GeoPoint { lat_deg: c.lat_deg, lon_deg: c.lon_deg })
}

/// The `live://` URI that shows site `icao` with the product closest to
/// `current_product` (an alias such as `N0Q` or a directory such as
/// `p94r0`) that the site offers: `N0Q` at a TDWR becomes `TZL` (long
/// range), and back; KMAX's `NXQ` (below 0.5°) at KTBW becomes `N0Q`. With
/// no current product, the site's default (`NXQ` at the four sites that
/// have tilts below 0.5°).
#[frb(sync)]
pub fn live_uri_for_site(icao: String, current_product: String) -> Result<String, String> {
    let site = sites::by_icao(&icao).ok_or_else(|| format!("unknown radar site {icao}"))?;
    let current = match ProductSpec::parse(&current_product) {
        Ok(spec) => spec,
        Err(_) => ProductSpec::for_choice(site.network, catalog::default_choice(site.network, &site.icao))
            .unwrap_or_default(),
    };
    let product = current.for_site(site.network, &site.icao);
    let label = if product == current && !current_product.trim().is_empty() {
        current_product.trim().to_ascii_uppercase()
    } else {
        product.alias().map_or_else(|| product.name().to_ascii_uppercase(), str::to_owned)
    };
    Ok(format!("live://{}/{label}", site.icao))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_follows_the_network() {
        let uri = |icao: &str, product: &str| live_uri_for_site(icao.into(), product.into()).unwrap();
        assert_eq!(uri("ktlx", "N0Q"), "live://KTLX/N0Q");
        assert_eq!(uri("TTPA", "N0Q"), "live://TTPA/TZL");
        assert_eq!(uri("KTBW", "TZL"), "live://KTBW/N0Q");
        assert_eq!(uri("KTBW", "TR0"), "live://KTBW/N0Q");
        assert_eq!(uri("TTPA", "TR0"), "live://TTPA/TR0", "a TDWR product stays on a TDWR");
        assert_eq!(uri("TTPA", "n0u"), "live://TTPA/TV0");
        assert_eq!(uri("KJAX", "P94R0"), "live://KJAX/P94R0", "same network: kept as given");
        assert_eq!(uri("TTPA", "DHR"), "live://TTPA/TZL", "no TDWR equivalent: reflectivity");
        assert_eq!(uri("KJAX", "N0B"), "live://KJAX/N0B", "HD stays HD");
        assert_eq!(uri("TTPA", "N0B"), "live://TTPA/TZL", "no HD on a TDWR");
        assert_eq!(uri("TTPA", "N1G"), "live://TTPA/TV1");
        assert!(live_uri_for_site("XXXX".into(), "N0Q".into()).is_err());
        assert_eq!(uri("KTBW", "NXQ"), "live://KTBW/N0Q", "no tilt below 0.5° at KTBW");
        assert_eq!(uri("KMAX", "NXQ"), "live://KMAX/NXQ");
        assert_eq!(uri("KMAX", "N0Q"), "live://KMAX/N0Q", "0.5° stays 0.5°");
        assert_eq!(uri("KMAX", ""), "live://KMAX/NXQ", "the default is the lowest tilt");
        assert_eq!(uri("KTBW", ""), "live://KTBW/N0Q");
    }

    #[test]
    fn search_reports_indexes_reasons_and_distances() {
        let all = radar_sites();
        let found = search_sites("33612".into(), None, None, 3);
        assert_eq!(found.len(), 3);
        assert!(["KTBW", "TTPA"].contains(&all[found[0].index as usize].icao.as_str()));
        assert_eq!((found[0].reason, found[0].detail.as_str()), (SiteMatchReason::Zip, "33612"));
        assert!(found[0].distance_km.unwrap() < 30.0);
        let near = search_sites(String::new(), Some(35.33), Some(-97.28), 8);
        assert_eq!(all[near[0].index as usize].icao, "KTLX");
        assert!(search_sites(String::new(), Some(35.33), None, 8).is_empty(), "both coordinates or none");
        assert!(zip_centroid("33612".into()).is_some() && zip_centroid("nope".into()).is_none());
        let pick = nearest_site_preferring(28.05, -82.45).unwrap();
        assert_eq!(all[pick as usize].icao, "KTBW");
    }

    #[test]
    fn projection_round_trips_through_the_site_table() {
        let all = radar_sites();
        let tbw = all.iter().position(|s| s.icao == "KTBW").unwrap();
        let tlx = all.iter().position(|s| s.icao == "KTLX").unwrap();
        let (lat, lon) = (all[tbw].lat_deg, all[tbw].lon_deg);
        let xy = project_sites(lat, lon).unwrap();
        assert_eq!(xy.len(), 2 * all.len());
        assert!(xy[2 * tbw].abs() < 1e-3 && xy[2 * tbw + 1].abs() < 1e-3, "the radar is at the origin");
        let (x, y) = (f64::from(xy[2 * tlx]), f64::from(xy[2 * tlx + 1]));
        assert!(x < -1000.0 && y > 500.0, "KTLX is far west-north-west: ({x}, {y})");
        let (px, py) = project_point(lat, lon, all[tlx].lat_deg, all[tlx].lon_deg).unwrap();
        assert!((px - x).abs() < 1e-2 && (py - y).abs() < 1e-2, "project_point agrees with project_sites");
        let p = unproject(lat, lon, x, y).unwrap();
        assert!((p.lat_deg - all[tlx].lat_deg).abs() < 1e-4 && (p.lon_deg - all[tlx].lon_deg).abs() < 1e-4);
        assert_eq!(nearest_site(p.lat_deg, p.lon_deg, 5.0), Some(tlx as u32));
        assert_eq!(nearest_site(0.0, 0.0, 5.0), None);

        let guam = all.iter().position(|s| s.icao == "PGUA").unwrap();
        assert!(xy[2 * guam].is_nan(), "the other side of the world is culled");
    }
}
