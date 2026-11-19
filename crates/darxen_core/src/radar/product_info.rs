//! What each supported radial product is: its label, value kind, range-bin
//! size, network and which PDB fields it fills.
//!
//! This table is the one place that lists supported products: rasterising,
//! labelling and the legend all look products up here, so supporting a new
//! product starts with adding its row.

/// The quantity a product's levels measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProductKind {
    /// dBZ.
    Reflectivity,
    /// Radial velocity, m/s (negative = towards the radar).
    Velocity,
}

/// The radar network a product comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Network {
    /// WSR-88D (NEXRAD): ICAO ids start with `K` in CONUS.
    Wsr88d,
    /// Terminal Doppler Weather Radar (via the SPG): ICAO ids start with `T`.
    Tdwr,
}

/// One row of the product table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProductInfo {
    /// Level III product code (PDB HW16).
    pub code: i16,
    /// Short display label, e.g. `BR`.
    pub label: &'static str,
    /// Long name, after ICD 2620001 Table III.
    pub name: &'static str,
    pub kind: ProductKind,
    /// Range covered by one bin.
    pub bin_size_km: f32,
    pub network: Network,
    /// Whether PDB HW47 (and HW48 for velocity) hold the product's maximum
    /// value as ICD 2620001 Table V defines it: max reflectivity in dBZ, or
    /// max inbound / outbound velocity in knots, both scaled by 1.
    ///
    /// `false` for the TDWR products, which Table V does not cover.
    pub max_value_in_pdb: bool,
}

/// Every supported radial product, by code.
pub const PRODUCTS: &[ProductInfo] = &[
    row(
        19,
        "BR",
        "Base Reflectivity (124 nmi)",
        ProductKind::Reflectivity,
        1.0,
        Network::Wsr88d,
        true,
    ),
    row(
        20,
        "BR",
        "Base Reflectivity (248 nmi)",
        ProductKind::Reflectivity,
        2.0,
        Network::Wsr88d,
        true,
    ),
    row(
        27,
        "BV",
        "Base Velocity",
        ProductKind::Velocity,
        1.0,
        Network::Wsr88d,
        true,
    ),
    row(
        94,
        "BR",
        "Base Reflectivity Data Array",
        ProductKind::Reflectivity,
        1.0,
        Network::Wsr88d,
        true,
    ),
    row(
        99,
        "BV",
        "Base Velocity Data Array",
        ProductKind::Velocity,
        0.25,
        Network::Wsr88d,
        true,
    ),
    row(
        153,
        "HR BR",
        "Super Resolution Digital Base Reflectivity",
        ProductKind::Reflectivity,
        0.25,
        Network::Wsr88d,
        true,
    ),
    row(
        154,
        "HR BV",
        "Super Resolution Digital Base Velocity",
        ProductKind::Velocity,
        0.25,
        Network::Wsr88d,
        true,
    ),
    row(
        180,
        "TBR",
        "TDWR Digital Base Reflectivity",
        ProductKind::Reflectivity,
        0.15,
        Network::Tdwr,
        false,
    ),
    row(
        182,
        "TBV",
        "TDWR Digital Base Velocity",
        ProductKind::Velocity,
        0.15,
        Network::Tdwr,
        false,
    ),
    row(
        186,
        "TBR LR",
        "TDWR Long Range Digital Base Reflectivity",
        ProductKind::Reflectivity,
        0.3,
        Network::Tdwr,
        false,
    ),
];

const fn row(
    code: i16,
    label: &'static str,
    name: &'static str,
    kind: ProductKind,
    bin_size_km: f32,
    network: Network,
    max_value_in_pdb: bool,
) -> ProductInfo {
    ProductInfo {
        code,
        label,
        name,
        kind,
        bin_size_km,
        network,
        max_value_in_pdb,
    }
}

/// The table row for product `code`, if it is supported.
pub fn product_info(code: i16) -> Option<&'static ProductInfo> {
    PRODUCTS.iter().find(|p| p.code == code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_found() {
        for (i, p) in PRODUCTS.iter().enumerate() {
            assert!(
                PRODUCTS[..i].iter().all(|q| q.code != p.code),
                "duplicate {}",
                p.code
            );
            assert_eq!(product_info(p.code), Some(p));
        }
        assert_eq!(product_info(58), None);
    }

    #[test]
    fn rows_match_the_old_product_kind_table() {
        let expected = [
            (19, ProductKind::Reflectivity, 1.0),
            (20, ProductKind::Reflectivity, 2.0),
            (27, ProductKind::Velocity, 1.0),
            (94, ProductKind::Reflectivity, 1.0),
            (99, ProductKind::Velocity, 0.25),
            (153, ProductKind::Reflectivity, 0.25),
            (154, ProductKind::Velocity, 0.25),
            (180, ProductKind::Reflectivity, 0.15),
            (182, ProductKind::Velocity, 0.15),
            (186, ProductKind::Reflectivity, 0.3),
        ];
        assert_eq!(PRODUCTS.len(), expected.len());
        for (code, kind, bin) in expected {
            let p = product_info(code).unwrap();
            assert_eq!((p.kind, p.bin_size_km), (kind, bin), "product {code}");
        }
        assert_eq!(product_info(186).unwrap().network, Network::Tdwr);
    }
}
