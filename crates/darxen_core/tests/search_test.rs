//! Radar site search and ZIP lookup against the embedded tables.

use darxen_core::{
    radar::product_info::Network,
    geo::LatLon,
    sites::{self, MatchReason, NEARBY_COUNT},
    zip,
};

fn icaos(matches: &[sites::SiteMatch]) -> Vec<&str> {
    matches.iter().map(|m| m.site.icao.as_str()).collect()
}

#[test]
fn zip_centroids() {
    // The Tampa ZCTA's internal point in the 2026 gazetteer.
    let c = zip::centroid("33612").expect("33612");
    assert!(c.distance_km(LatLon::new(28.050827, -82.449573)) < 5.0, "{c:?}");
    assert_eq!(zip::centroid("00000"), None);
}

#[test]
fn a_zip_lists_the_nearest_sites_from_its_centroid() {
    let tampa = sites::search("33612", None, 20);
    assert_eq!(tampa.len(), NEARBY_COUNT);
    assert!(["KTBW", "TTPA"].contains(&tampa[0].site.icao.as_str()), "{:?}", icaos(&tampa));
    assert!(tampa.iter().all(|m| m.reason == MatchReason::Zip("33612".into())));
    let d: Vec<f64> = tampa.iter().map(|m| m.distance_km.unwrap()).collect();
    assert!(d.windows(2).all(|w| w[0] <= w[1]) && d[0] < 30.0, "{d:?}");

    let norman = sites::search(" 73069 ", None, 20);
    // Norman: the OKC TDWR is a little closer than KTLX; both lead.
    assert!(["KTLX", "TOKC"].contains(&norman[0].site.icao.as_str()), "{:?}", icaos(&norman));
    assert!(icaos(&norman[..2]).contains(&"KTLX"), "{:?}", icaos(&norman));
    assert!(sites::search("00000", None, 20).is_empty());
}

#[test]
fn a_state_code_lists_that_states_sites() {
    let fl = sites::search("FL", None, 50);
    assert!(fl.len() >= 8, "{:?}", icaos(&fl));
    assert!(fl.iter().all(|m| m.site.state == "FL" && m.reason == MatchReason::State));
    assert!(icaos(&fl).contains(&"KTBW") && icaos(&fl).contains(&"TTPA"));
    assert_eq!(icaos(&sites::search("fl", None, 50)), icaos(&fl), "any case");
}

#[test]
fn ids_and_names() {
    for q in ["tbw", "KTBW", " ktbw "] {
        let found = sites::search(q, None, 10);
        assert_eq!((found[0].site.icao.as_str(), &found[0].reason), ("KTBW", &MatchReason::Icao), "{q}");
    }
    assert_eq!(sites::search("ttpa", None, 10)[0].site.icao, "TTPA");
    let prefix = sites::search("KTL", None, 10);
    assert!(prefix.iter().all(|m| m.site.icao.starts_with("KTL")), "{:?}", icaos(&prefix));

    let oklahoma = sites::search("oklahoma", None, 10);
    assert!(!oklahoma.is_empty() && oklahoma.iter().all(|m| m.reason == MatchReason::Name));
    assert!(oklahoma.iter().any(|m| m.site.icao == "KTLX"), "{:?}", icaos(&oklahoma));
    assert!(sites::search("xyzzy", None, 10).is_empty());
}

#[test]
fn exact_ids_come_first_then_prefixes_then_names_each_by_distance() {
    // Near Tampa, `tampa` names TTPA and KTBW's area; ordered by distance.
    let near = Some(LatLon::new(28.05, -82.45));
    let tampa = sites::search("tampa", near, 10);
    let d: Vec<f64> = tampa.iter().map(|m| m.distance_km.unwrap()).collect();
    assert!(d.windows(2).all(|w| w[0] <= w[1]), "{d:?}");
    let mixed = sites::search("KT", near, 100);
    assert!(mixed.iter().all(|m| m.reason == MatchReason::Icao));
    assert_eq!(mixed[0].site.icao, "KTBW", "nearest first: {:?}", icaos(&mixed[..3]));
}

#[test]
fn an_empty_query_near_a_point_lists_the_nearest() {
    let near = LatLon::new(35.33, -97.28);
    let found = sites::search("", Some(near), 20);
    assert_eq!(found.len(), NEARBY_COUNT);
    assert_eq!(found[0].site.icao, "KTLX");
    assert!(found.iter().all(|m| m.reason == MatchReason::Nearby));
    let d: Vec<f64> = found.iter().map(|m| m.distance_km.unwrap()).collect();
    assert!(d.windows(2).all(|w| w[0] <= w[1]));
    assert!(sites::search("", None, 20).is_empty());
    assert_eq!(sites::search("", Some(near), 3).len(), 3, "the limit applies");
}

#[test]
fn automatic_selection_prefers_wsr88d() {
    // Charlotte's TDWR is 131 km closer than any WSR-88D at its own site:
    // under 150, so the WSR-88D wins.
    let tclt = sites::by_icao("TCLT").unwrap();
    let site = sites::nearest_preferring(tclt.location()).unwrap().site;
    assert_eq!(site.network, Network::Wsr88d, "{}", site.icao);
    // In Tampa, KTBW.
    assert_eq!(sites::nearest_preferring(LatLon::new(28.05, -82.45)).unwrap().site.icao, "KTBW");
}
