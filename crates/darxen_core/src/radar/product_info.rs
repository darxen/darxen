//! What each supported radial product is: its family, label, units,
//! range-bin size, network and which PDB fields it fills.
//!
//! This table is the one place that lists supported products: rasterising,
//! labelling and the legend all look products up here, so supporting a new
//! product starts with adding its row.

/// What a product shows, independent of tilt, resolution and network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProductFamily {
    /// dBZ.
    Reflectivity,
    /// Radial velocity (negative = towards the radar).
    Velocity,
    /// Radial velocity minus the storm motion.
    StormRelativeVelocity,
    SpectrumWidth,
    /// ZDR, dB.
    DifferentialReflectivity,
    /// CC (ρhv), unitless.
    CorrelationCoefficient,
    /// KDP, °/km.
    SpecificDifferentialPhase,
    /// HCA classes.
    HydrometeorClass,
}

impl ProductFamily {
    /// Every family, in toolbar and key order (`1`–`8`).
    pub const ALL: [ProductFamily; 8] = [
        Self::Reflectivity,
        Self::Velocity,
        Self::StormRelativeVelocity,
        Self::SpectrumWidth,
        Self::DifferentialReflectivity,
        Self::CorrelationCoefficient,
        Self::SpecificDifferentialPhase,
        Self::HydrometeorClass,
    ];

    /// Plain-English name for menus: `Storm-relative velocity`.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Reflectivity => "Reflectivity",
            Self::Velocity => "Velocity",
            Self::StormRelativeVelocity => "Storm-relative velocity",
            Self::SpectrumWidth => "Spectrum width",
            Self::DifferentialReflectivity => "Differential reflectivity",
            Self::CorrelationCoefficient => "Correlation coefficient",
            Self::SpecificDifferentialPhase => "Specific differential phase",
            Self::HydrometeorClass => "Hydrometeor classification",
        }
    }

    /// Compact code: `BR`, `BV`, `SRV`, `SW`, `ZDR`, `CC`, `KDP`, `HCA`.
    pub fn short(self) -> &'static str {
        match self {
            Self::Reflectivity => "BR",
            Self::Velocity => "BV",
            Self::StormRelativeVelocity => "SRV",
            Self::SpectrumWidth => "SW",
            Self::DifferentialReflectivity => "ZDR",
            Self::CorrelationCoefficient => "CC",
            Self::SpecificDifferentialPhase => "KDP",
            Self::HydrometeorClass => "HCA",
        }
    }

    /// Velocity-like families, whose values follow the viewer's velocity
    /// units and whose level 1 can be range folded.
    pub fn is_velocity(self) -> bool {
        matches!(self, Self::Velocity | Self::StormRelativeVelocity | Self::SpectrumWidth)
    }
}

/// Units of a product's values (after decoding: 16-level knots are
/// converted to m/s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Units {
    Dbz,
    MetersPerSecond,
    /// ZDR.
    Db,
    /// CC.
    Unitless,
    /// KDP.
    DegreesPerKm,
    /// HCA: levels are class codes, not values.
    Category,
}

/// The radar network a product comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Network {
    /// WSR-88D (NEXRAD): ICAO ids start with `K` in CONUS.
    Wsr88d,
    /// Terminal Doppler Weather Radar (via the SPG): ICAO ids start with `T`.
    Tdwr,
}

/// Which maximum (or range) PDB HW47/HW48 hold, per ICD 2620001 Table V.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaxField {
    /// Not in the PDB (the TDWR products, which Table V does not cover;
    /// HCA; CC and KDP, whose HW47/48 scaling the ICD leaves unclear).
    None,
    /// HW47: max reflectivity, dBZ (−33 = unavailable).
    Reflectivity,
    /// HW47 / HW48: max inbound / outbound velocity, knots.
    Velocity,
    /// HW47: max spectrum width, knots.
    SpectrumWidth,
    /// HW47 / HW48: min / max ZDR, dB × 10.
    DifferentialReflectivity,
}

/// One row of the product table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProductInfo {
    /// Level III product code (PDB HW16).
    pub code: i16,
    /// Compact display label for the overlay, e.g. `BR`, `HR BV`.
    pub label: &'static str,
    /// Long name, after ICD 2620001 Table III.
    pub name: &'static str,
    pub family: ProductFamily,
    pub units: Units,
    /// Range covered by one bin.
    pub bin_size_km: f32,
    pub network: Network,
    pub max_field: MaxField,
}

use MaxField as M;
use ProductFamily as F;

/// Every supported radial product, by code. Bin sizes from ICD 2620001
/// Table III, checked against the fixtures.
pub const PRODUCTS: &[ProductInfo] = &[
    row(19, "BR", "Base Reflectivity (124 nmi)", F::Reflectivity, 1.0, Network::Wsr88d, M::Reflectivity),
    row(20, "BR", "Base Reflectivity (248 nmi)", F::Reflectivity, 2.0, Network::Wsr88d, M::Reflectivity),
    row(27, "BV", "Base Velocity", F::Velocity, 1.0, Network::Wsr88d, M::Velocity),
    row(30, "SW", "Base Spectrum Width", F::SpectrumWidth, 1.0, Network::Wsr88d, M::SpectrumWidth),
    row(56, "SRV", "Storm Relative Mean Radial Velocity", F::StormRelativeVelocity, 1.0, Network::Wsr88d, M::Velocity),
    row(94, "BR", "Base Reflectivity Data Array", F::Reflectivity, 1.0, Network::Wsr88d, M::Reflectivity),
    row(99, "BV", "Base Velocity Data Array", F::Velocity, 0.25, Network::Wsr88d, M::Velocity),
    row(153, "HR BR", "Super Resolution Digital Base Reflectivity", F::Reflectivity, 0.25, Network::Wsr88d, M::Reflectivity),
    row(154, "HR BV", "Super Resolution Digital Base Velocity", F::Velocity, 0.25, Network::Wsr88d, M::Velocity),
    row(159, "ZDR", "Digital Differential Reflectivity", F::DifferentialReflectivity, 0.25, Network::Wsr88d, M::DifferentialReflectivity),
    row(161, "CC", "Digital Correlation Coefficient", F::CorrelationCoefficient, 0.25, Network::Wsr88d, M::None),
    row(163, "KDP", "Digital Specific Differential Phase", F::SpecificDifferentialPhase, 0.25, Network::Wsr88d, M::None),
    row(165, "HCA", "Digital Hydrometeor Classification", F::HydrometeorClass, 0.25, Network::Wsr88d, M::None),
    row(180, "TBR", "TDWR Digital Base Reflectivity", F::Reflectivity, 0.15, Network::Tdwr, M::None),
    row(182, "TBV", "TDWR Digital Base Velocity", F::Velocity, 0.15, Network::Tdwr, M::None),
    row(186, "TBR LR", "TDWR Long Range Digital Base Reflectivity", F::Reflectivity, 0.3, Network::Tdwr, M::None),
];

const fn row(
    code: i16,
    label: &'static str,
    name: &'static str,
    family: ProductFamily,
    bin_size_km: f32,
    network: Network,
    max_field: MaxField,
) -> ProductInfo {
    let units = match family {
        F::Reflectivity => Units::Dbz,
        F::Velocity | F::StormRelativeVelocity | F::SpectrumWidth => Units::MetersPerSecond,
        F::DifferentialReflectivity => Units::Db,
        F::CorrelationCoefficient => Units::Unitless,
        F::SpecificDifferentialPhase => Units::DegreesPerKm,
        F::HydrometeorClass => Units::Category,
    };
    ProductInfo { code, label, name, family, units, bin_size_km, network, max_field }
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
            assert!(PRODUCTS[..i].iter().all(|q| q.code != p.code), "duplicate {}", p.code);
            assert_eq!(product_info(p.code), Some(p));
        }
        assert_eq!(product_info(58), None);
    }

    #[test]
    fn rows() {
        let expected = [
            (19, F::Reflectivity, 1.0),
            (20, F::Reflectivity, 2.0),
            (27, F::Velocity, 1.0),
            (30, F::SpectrumWidth, 1.0),
            (56, F::StormRelativeVelocity, 1.0),
            (94, F::Reflectivity, 1.0),
            (99, F::Velocity, 0.25),
            (153, F::Reflectivity, 0.25),
            (154, F::Velocity, 0.25),
            (159, F::DifferentialReflectivity, 0.25),
            (161, F::CorrelationCoefficient, 0.25),
            (163, F::SpecificDifferentialPhase, 0.25),
            (165, F::HydrometeorClass, 0.25),
            (180, F::Reflectivity, 0.15),
            (182, F::Velocity, 0.15),
            (186, F::Reflectivity, 0.3),
        ];
        assert_eq!(PRODUCTS.len(), expected.len());
        for (code, family, bin) in expected {
            let p = product_info(code).unwrap();
            assert_eq!((p.family, p.bin_size_km), (family, bin), "product {code}");
        }
        assert_eq!(product_info(186).unwrap().network, Network::Tdwr);
        assert_eq!(product_info(161).unwrap().units, Units::Unitless);
        assert_eq!(product_info(30).unwrap().units, Units::MetersPerSecond, "knots decode to m/s");
    }

    #[test]
    fn family_names() {
        let names: Vec<_> = ProductFamily::ALL.iter().map(|f| (f.short(), f.display_name())).collect();
        assert_eq!(names[2], ("SRV", "Storm-relative velocity"));
        assert_eq!(names[7], ("HCA", "Hydrometeor classification"));
        assert!(ProductFamily::SpectrumWidth.is_velocity());
        assert!(!ProductFamily::CorrelationCoefficient.is_velocity());
    }
}
