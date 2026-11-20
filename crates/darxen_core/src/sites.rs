//! Every WSR-88D and TDWR radar site: id, network, name and location.
//!
//! The table is `data/radar_sites.csv`, generated from NCEI HOMR's
//! `nexrad-stations.txt` by `radar-sites` (crates/darxen_mapprep) and
//! embedded at compile time.

use std::sync::LazyLock;

use crate::radar::product_info::Network;

/// One radar site.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarSite {
    /// Four-letter id, upper case: `KTBW`, `TTPA`, `PHKI`.
    pub icao: String,
    pub network: Network,
    /// Place name, title case: `Tampa`.
    pub name: String,
    /// Two-letter state or territory, empty outside the US.
    pub state: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub elevation_ft: f64,
}

static SITES: LazyLock<Vec<RadarSite>> = LazyLock::new(|| parse(include_str!("../data/radar_sites.csv")));

/// Every site, sorted by ICAO id.
pub fn all() -> &'static [RadarSite] {
    &SITES
}

/// The site with id `id`, ignoring case. A three-letter id is a CONUS
/// WSR-88D id: `TBW` finds `KTBW`.
pub fn by_icao(id: &str) -> Option<&'static RadarSite> {
    let id = id.trim();
    let find = |icao: &str| all().iter().find(|s| s.icao.eq_ignore_ascii_case(icao));
    match id.len() {
        4 => find(id),
        3 => find(&format!("K{id}")),
        _ => None,
    }
}

/// The site closest to (`lat`, `lon`) within `max_km`, and its distance.
pub fn nearest(lat: f64, lon: f64, max_km: f64) -> Option<(&'static RadarSite, f64)> {
    nearest_where(lat, lon, max_km, |_| true)
}

/// [`nearest`] among the sites of one network.
pub fn nearest_on(network: Network, lat: f64, lon: f64, max_km: f64) -> Option<(&'static RadarSite, f64)> {
    nearest_where(lat, lon, max_km, |s| s.network == network)
}

fn nearest_where(
    lat: f64,
    lon: f64,
    max_km: f64,
    keep: impl Fn(&RadarSite) -> bool,
) -> Option<(&'static RadarSite, f64)> {
    all()
        .iter()
        .filter(|s| keep(s))
        .map(|s| (s, haversine_km(lat, lon, s.lat_deg, s.lon_deg)))
        .filter(|&(_, d)| d <= max_km)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Great-circle distance on a 6371 km sphere.
pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * 6371.0 * a.sqrt().min(1.0).asin()
}

/// Parses the CSV; it is checked in and tested, so a bad row is a bug.
fn parse(csv: &str) -> Vec<RadarSite> {
    let mut rows = csv.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let header = rows.next().expect("radar_sites.csv has a header");
    assert_eq!(header, "icao,network,name,state,lat,lon,elevation_ft", "radar_sites.csv columns");
    rows.map(|row| {
        let f: Vec<&str> = row.split(',').collect();
        assert_eq!(f.len(), 7, "radar_sites.csv row {row:?}");
        let num = |s: &str| s.parse::<f64>().unwrap_or_else(|_| panic!("radar_sites.csv number in {row:?}"));
        RadarSite {
            icao: f[0].to_owned(),
            network: match f[1] {
                "wsr88d" => Network::Wsr88d,
                "tdwr" => Network::Tdwr,
                other => panic!("radar_sites.csv network {other:?}"),
            },
            name: f[2].to_owned(),
            state: f[3].to_owned(),
            lat_deg: num(f[4]),
            lon_deg: num(f[5]),
            elevation_ft: num(f[6]),
        }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_parses_with_both_networks() {
        let sites = all();
        let count = |n| sites.iter().filter(|s| s.network == n).count();
        assert!(count(Network::Wsr88d) >= 150, "{} WSR-88D", count(Network::Wsr88d));
        assert!(count(Network::Tdwr) >= 40, "{} TDWR", count(Network::Tdwr));
        for w in sites.windows(2) {
            assert!(w[0].icao < w[1].icao, "sorted, unique: {} {}", w[0].icao, w[1].icao);
        }
        for s in sites {
            assert!((-90.0..=90.0).contains(&s.lat_deg) && (-180.0..=180.0).contains(&s.lon_deg), "{s:?}");
            assert!(s.icao.len() == 4 && !s.name.is_empty(), "{s:?}");
        }
    }

    #[test]
    fn lookup_by_id() {
        for id in ["ktbw", "TBW", "KTBW", " tbw "] {
            assert_eq!(by_icao(id).map(|s| s.icao.as_str()), Some("KTBW"), "{id:?}");
        }
        let tpa = by_icao("TTPA").unwrap();
        assert_eq!((tpa.network, tpa.state.as_str()), (Network::Tdwr, "FL"));
        assert_eq!(by_icao("PHKI").unwrap().network, Network::Wsr88d);
        assert!(by_icao("XXXX").is_none() && by_icao("KT").is_none());
    }

    #[test]
    fn nearest_picks_the_closer_tampa_radar() {
        let ktbw = by_icao("KTBW").unwrap();
        let ttpa = by_icao("TTPA").unwrap();
        let (s, d) = nearest(ktbw.lat_deg + 0.001, ktbw.lon_deg, 3.0).unwrap();
        assert_eq!(s.icao, "KTBW");
        assert!(d < 0.2);
        assert_eq!(nearest(ttpa.lat_deg, ttpa.lon_deg - 0.001, 3.0).unwrap().0.icao, "TTPA");
        assert!(nearest(0.0, 0.0, 100.0).is_none());
    }

    #[test]
    fn haversine_matches_a_known_distance() {
        // One degree of latitude ≈ 111.19 km on this sphere.
        assert!((haversine_km(27.0, -82.0, 28.0, -82.0) - 111.19).abs() < 0.01);
    }
}
