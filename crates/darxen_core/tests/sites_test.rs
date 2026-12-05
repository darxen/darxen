//! The generated site table against the legacy C client's `Sites.xml`
//! (`tests/legacy_sites.xml`, copied from `darxen-c/src/darxen/`).

use darxen_core::sites;

/// Legacy sites no longer in the table, and why.
const REMOVED: [(&str, &str); 1] = [("KLIX", "New Orleans: replaced by KHDC (Hammond) in 2025")];

/// Legacy coordinates that were wrong, and how far the table's are allowed
/// to differ from them (degrees).
const LEGACY_ERRORS: [(&str, f64); 1] = [("KFDX", 0.011)]; // legacy lon −103.629; HOMR −103.6189

/// `(id, lat, lon)` of every `<Site>` in the legacy file.
fn legacy_sites() -> Vec<(String, f64, f64)> {
    let xml = include_str!("legacy_sites.xml");
    let tag = |block: &str, name: &str| -> String {
        let open = format!("<{name}>");
        let start = block.find(&open).unwrap_or_else(|| panic!("no {name} in {block}")) + open.len();
        let end = block[start..].find('<').unwrap() + start;
        block[start..end].trim().to_owned()
    };
    xml.split("<Site>")
        .skip(1)
        .map(|block| {
            (
                tag(block, "ID").to_ascii_uppercase(),
                tag(block, "Lat").parse().unwrap(),
                tag(block, "Lon").parse().unwrap(),
            )
        })
        .collect()
}

#[test]
fn every_legacy_site_is_listed_at_the_same_place() {
    let legacy = legacy_sites();
    assert!(legacy.len() >= 150, "{} legacy sites", legacy.len());
    for (id, lat, lon) in legacy {
        if let Some((_, why)) = REMOVED.iter().find(|(r, _)| *r == id) {
            assert!(sites::by_icao(&id).is_none(), "{id} is back ({why}): drop it from REMOVED");
            continue;
        }
        let site = sites::by_icao(&id).unwrap_or_else(|| panic!("{id} missing from radar_sites.csv"));
        let tolerance = LEGACY_ERRORS.iter().find(|(e, _)| *e == id).map_or(0.01, |&(_, t)| t);
        assert!(
            (site.lat_deg - lat).abs() < tolerance && (site.lon_deg - lon).abs() < tolerance,
            "{id}: table ({}, {}) vs legacy ({lat}, {lon})",
            site.lat_deg,
            site.lon_deg
        );
    }
}

#[test]
fn fixture_metadata_names_sites_from_the_table() {
    use darxen_core::radar::{self, RadarRaster};
    for (file, icao) in [
        ("p94r0-sample.sn", "KTBW"),
        ("tdwr-base-48nmi-sample.last", "TTPA"),
        ("../samples/tdwr-long-range-sample.sn", "TTPA"),
    ] {
        let bytes = std::fs::read(format!("{}/tests/fixtures/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let raster = RadarRaster::from_product(&radar::parse(&bytes).unwrap()).unwrap();
        assert_eq!(raster.metadata.site_icao, icao, "{file}");
        let found = sites::nearest(darxen_core::geo::LatLon::new(raster.site_lat, raster.site_lon), 3.0).unwrap();
        let (nearest, km) = (found.site, found.distance_km);
        assert_eq!(nearest.icao, icao, "{file}: {km} km from the listed site");
    }
}

/// `tests/samples/` rather than `tests/fixtures/`, which tests also read as
/// one loop directory.
#[test]
fn tdwr_long_range_reaches_225_nmi() {
    use darxen_core::radar::{self, RadarRaster};
    let bytes = std::fs::read(format!("{}/tests/samples/tdwr-long-range-sample.sn", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let raster = RadarRaster::from_product(&radar::parse(&bytes).unwrap()).unwrap();
    assert_eq!(raster.metadata.product_code, 186);
    // 1390 bins of 0.3 km: 417 km = 225 nmi, the TDWR long-range scan's
    // reach (WSR-88D base reflectivity reaches 248 nmi, 460 km).
    assert_eq!(raster.geometry.texture_size().0, 1390);
    assert!((raster.max_range_km - 225.0 * 1.852).abs() < 1.0, "{} km", raster.max_range_km);
}
