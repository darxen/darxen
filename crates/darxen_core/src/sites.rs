//! Every WSR-88D and TDWR radar site: id, network, name and location.
//!
//! The table is `data/radar_sites.csv`, generated from NCEI HOMR's
//! `nexrad-stations.txt` by `radar-sites` (crates/darxen_mapprep) and
//! embedded at compile time.

use std::sync::LazyLock;

use crate::geo::LatLon;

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

impl RadarSite {
    /// Where the radar is.
    pub fn location(&self) -> LatLon {
        LatLon::new(self.lat_deg, self.lon_deg)
    }
}

/// A site found near a position, and how far from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearestSite {
    pub site: &'static RadarSite,
    pub distance_km: f64,
}

/// The site closest to `at` within `max_km`.
pub fn nearest(at: LatLon, max_km: f64) -> Option<NearestSite> {
    nearest_where(at, max_km, |_| true)
}

/// [`nearest`] among the sites of one network.
pub fn nearest_on(network: Network, at: LatLon, max_km: f64) -> Option<NearestSite> {
    nearest_where(at, max_km, |s| s.network == network)
}

fn nearest_where(at: LatLon, max_km: f64, keep: impl Fn(&RadarSite) -> bool) -> Option<NearestSite> {
    all()
        .iter()
        .filter(|s| keep(s))
        .map(|site| NearestSite { site, distance_km: at.distance_km(site.location()) })
        .filter(|n| n.distance_km <= max_km)
        .min_by(|a, b| a.distance_km.total_cmp(&b.distance_km))
}

/// How far closer a TDWR must be than the nearest WSR-88D for
/// [`nearest_preferring`] to pick it.
pub const TDWR_PREFERENCE_KM: f64 = 150.0;

/// The radar to pick automatically for `at`: the nearest WSR-88D,
/// unless a TDWR is more than [`TDWR_PREFERENCE_KM`] closer. TDWRs are
/// short-range and lack dual-pol and storm-relative velocity.
pub fn nearest_preferring(at: LatLon) -> Option<NearestSite> {
    prefer(nearest_on(Network::Wsr88d, at, f64::INFINITY), nearest_on(Network::Tdwr, at, f64::INFINITY))
}

/// The rule of [`nearest_preferring`], given the nearest of each network.
fn prefer(wsr: Option<NearestSite>, tdwr: Option<NearestSite>) -> Option<NearestSite> {
    match (wsr, tdwr) {
        (Some(w), Some(t)) if t.distance_km + TDWR_PREFERENCE_KM < w.distance_km => Some(t),
        (Some(w), _) => Some(w),
        (None, t) => t,
    }
}

/// Why a site matched a [`search`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchReason {
    /// Its id: `KTBW`, `TBW`, `KTB…`.
    Icao,
    /// Its place name contains the query.
    Name,
    /// It is in the two-letter state or territory queried.
    State,
    /// It is among the nearest to this ZIP code's centroid.
    Zip(String),
    /// It is the nearest to this city (found by the app's city search).
    City(String),
    /// It is among the nearest to the given position (empty query).
    Nearby,
}

/// One [`search`] result.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteMatch {
    pub site: &'static RadarSite,
    pub reason: MatchReason,
    /// From the ZIP centroid for [`MatchReason::Zip`], otherwise from
    /// `near` when given.
    pub distance_km: Option<f64>,
}

/// Sites listed for a ZIP code or an empty query: the nearest this many.
pub const NEARBY_COUNT: usize = 8;

/// Finds radar sites for what someone typed, at most `limit`:
///
/// * five digits: a ZIP code, and the [`NEARBY_COUNT`] sites nearest its
///   centroid (none for an unknown ZIP);
/// * two letters that are a state or territory with radars: its sites;
/// * otherwise ids (exact, `TBW` for `KTBW`, then prefixes) and then place
///   names containing the query;
/// * empty, with `near`: the [`NEARBY_COUNT`] nearest sites.
///
/// Case and surrounding space are ignored. Within each group, sites are
/// ordered by distance from `near` when given, else by id.
pub fn search(query: &str, near: Option<LatLon>, limit: usize) -> Vec<SiteMatch> {
    let q = query.trim().to_ascii_uppercase();
    let distance = |s: &RadarSite, from: Option<LatLon>| from.map(|p| p.distance_km(s.location()));
    let nearest_to = |p: LatLon, reason: MatchReason| {
        let mut all: Vec<SiteMatch> = all()
            .iter()
            .map(|site| SiteMatch { site, reason: reason.clone(), distance_km: distance(site, Some(p)) })
            .collect();
        all.sort_by(|a, b| a.distance_km.unwrap_or(0.0).total_cmp(&b.distance_km.unwrap_or(0.0)));
        all.truncate(NEARBY_COUNT.min(limit));
        all
    };

    if q.is_empty() {
        return near.map_or_else(Vec::new, |p| nearest_to(p, MatchReason::Nearby));
    }
    if q.len() == 5 && q.bytes().all(|b| b.is_ascii_digit()) {
        return crate::zip::centroid(&q).map_or_else(Vec::new, |p| nearest_to(p, MatchReason::Zip(q.clone())));
    }

    // (group, site, reason): 0 exact id, 1 id prefix, 2 name; states alone.
    let mut found: Vec<(u8, &'static RadarSite, MatchReason)> = Vec::new();
    if q.len() == 2 && q.bytes().all(|b| b.is_ascii_alphabetic()) && all().iter().any(|s| s.state == q) {
        found.extend(all().iter().filter(|s| s.state == q).map(|s| (0, s, MatchReason::State)));
    } else {
        let k = format!("K{q}");
        let name = q.to_lowercase();
        for site in all() {
            if site.icao == q || (q.len() == 3 && site.icao == k) {
                found.push((0, site, MatchReason::Icao));
            } else if site.icao.starts_with(&q) {
                found.push((1, site, MatchReason::Icao));
            } else if name.len() >= 2 && site.name.to_lowercase().contains(&name) {
                found.push((2, site, MatchReason::Name));
            }
        }
    }
    let mut matches: Vec<(u8, SiteMatch)> = found
        .into_iter()
        .map(|(group, site, reason)| (group, SiteMatch { site, reason, distance_km: distance(site, near) }))
        .collect();
    matches.sort_by(|(ga, a), (gb, b)| {
        ga.cmp(gb).then_with(|| match (a.distance_km, b.distance_km) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            _ => a.site.icao.cmp(&b.site.icao),
        })
    });
    matches.into_iter().map(|(_, m)| m).take(limit).collect()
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
    fn a_tdwr_wins_only_when_much_closer() {
        let at = |icao, distance_km| Some(NearestSite { site: by_icao(icao).unwrap(), distance_km });
        let (w, t) = ("KTBW", "TTPA");
        assert_eq!(prefer(at(w, 200.0), at(t, 60.0)), at(w, 200.0), "140 km closer");
        assert_eq!(prefer(at(w, 200.0), at(t, 40.0)), at(t, 40.0), "160 km closer");
        assert_eq!(prefer(None, at(t, 40.0)), at(t, 40.0));
        assert_eq!(prefer(None, None), None);
    }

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
        let found = nearest(LatLon::new(ktbw.lat_deg + 0.001, ktbw.lon_deg), 3.0).unwrap();
        assert_eq!(found.site.icao, "KTBW");
        assert!(found.distance_km < 0.2);
        assert_eq!(nearest(LatLon::new(ttpa.lat_deg, ttpa.lon_deg - 0.001), 3.0).unwrap().site.icao, "TTPA");
        assert!(nearest(LatLon::new(0.0, 0.0), 100.0).is_none());
    }
}
