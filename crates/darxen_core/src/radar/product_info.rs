//! What each supported product is: its family, label, units, shape (range
//! bins or grid cells), network and which PDB fields it fills.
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
    /// The highest dBZ in any tilt above each spot (37, 38).
    CompositeReflectivity,
    /// The highest dBZ in a layer: low, mid or high (66, 67, 90).
    LayerReflectivity,
    /// Echo tops, kft (41, and the digital 135).
    EchoTops,
    /// Vertically integrated liquid, kg/m² (57, and the digital 134).
    Vil,
    /// Liquid-equivalent accumulation over a period, inches: 1 hour (170),
    /// the storm total (172) and the user-selectable periods (173).
    Precipitation,
    /// Liquid-equivalent precipitation rate, inches per hour (176).
    PrecipitationRate,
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

    /// The whole-volume families, in "More" menu order. They have no digit
    /// keys, and their products cover the volume, not a tilt: grids, plus
    /// the digital echo tops and VIL (polar, but with no elevation).
    pub const WHOLE_VOLUME: [ProductFamily; 4] =
        [Self::CompositeReflectivity, Self::LayerReflectivity, Self::EchoTops, Self::Vil];

    /// The precipitation estimates, in "More" menu order. Whole-volume
    /// too: polar, but with no elevation.
    pub const PRECIPITATION: [ProductFamily; 2] = [Self::PrecipitationRate, Self::Precipitation];

    /// Every family with no digit key, in "More" menu order:
    /// [`Self::WHOLE_VOLUME`], then [`Self::PRECIPITATION`].
    pub fn more() -> impl Iterator<Item = ProductFamily> {
        Self::WHOLE_VOLUME.into_iter().chain(Self::PRECIPITATION)
    }

    /// Whether the family's products cover the whole volume, not a tilt
    /// (see [`Self::WHOLE_VOLUME`] and [`Self::PRECIPITATION`]).
    pub fn is_whole_volume(self) -> bool {
        Self::WHOLE_VOLUME.contains(&self) || Self::PRECIPITATION.contains(&self)
    }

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
            Self::CompositeReflectivity => "Composite reflectivity",
            Self::LayerReflectivity => "Layer reflectivity",
            Self::EchoTops => "Echo tops",
            Self::Vil => "Vertically integrated liquid",
            Self::Precipitation => "Precipitation",
            Self::PrecipitationRate => "Precipitation rate",
        }
    }

    /// Compact code: `BR`, `BV`, `SRV`, `SW`, `ZDR`, `CC`, `KDP`, `HCA`, `CR`,
    /// `LRM`, `ET`, `VIL`, `PRECIP`, `RATE`.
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
            Self::CompositeReflectivity => "CR",
            Self::LayerReflectivity => "LRM",
            Self::EchoTops => "ET",
            Self::Vil => "VIL",
            Self::Precipitation => "PRECIP",
            Self::PrecipitationRate => "RATE",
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
    /// Echo tops: thousands of feet.
    Kft,
    /// VIL.
    KgPerM2,
    /// Precipitation accumulation, liquid equivalent.
    Inches,
    /// Precipitation rate, liquid equivalent.
    InchesPerHour,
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
    /// HW47: max echo top, kft.
    EchoTops,
    /// HW47: max VIL, kg/m².
    Vil,
    /// HW47: max VIL as a digital level (134), converted through the
    /// frame's scale.
    VilLevel,
    /// HW47: max accumulation, tenths of an inch.
    PrecipTenths,
    /// HW47: max rate, thousandths of an inch per hour.
    RateThousandths,
}

/// How a product lays out its data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// Radials of range bins, `bin_size_km` each.
    Radial { bin_size_km: f32 },
    /// A square grid of `cell_km` cells centred on the radar.
    Grid { cell_km: f32 },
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
    /// Range bins or grid cells, and their size.
    pub shape: Shape,
    /// The network whose site table names the radar. The whole-volume
    /// products come from TDWRs too; their radar is looked up on either.
    pub network: Network,
    pub max_field: MaxField,
}

use MaxField as M;
use ProductFamily as F;

/// Every supported product, by code. Bin and cell sizes from ICD 2620001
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
    row(134, "HR VIL", "Digital High Resolution VIL", F::Vil, 1.0, Network::Wsr88d, M::VilLevel),
    row(135, "HR ET", "Digital High Resolution Enhanced Echo Tops", F::EchoTops, 1.0, Network::Wsr88d, M::EchoTops),
    row(170, "PRECIP", "Digital Accumulation Array", F::Precipitation, 0.25, Network::Wsr88d, M::PrecipTenths),
    row(172, "PRECIP", "Digital Storm Total Accumulation", F::Precipitation, 0.25, Network::Wsr88d, M::PrecipTenths),
    row(173, "PRECIP", "Digital User-Selectable Accumulation", F::Precipitation, 0.25, Network::Wsr88d, M::PrecipTenths),
    row(176, "RATE", "Digital Instantaneous Precipitation Rate", F::PrecipitationRate, 0.25, Network::Wsr88d, M::RateThousandths),
    row(180, "TBR", "TDWR Digital Base Reflectivity", F::Reflectivity, 0.15, Network::Tdwr, M::None),
    row(182, "TBV", "TDWR Digital Base Velocity", F::Velocity, 0.15, Network::Tdwr, M::None),
    row(186, "TBR LR", "TDWR Long Range Digital Base Reflectivity", F::Reflectivity, 0.3, Network::Tdwr, M::None),
    grid(37, "CR", "Composite Reflectivity (124 nmi)", F::CompositeReflectivity, 1.0, M::Reflectivity),
    grid(38, "CR", "Composite Reflectivity (248 nmi)", F::CompositeReflectivity, 4.0, M::Reflectivity),
    grid(41, "ET", "Echo Tops", F::EchoTops, 4.0, M::EchoTops),
    grid(57, "VIL", "Vertically Integrated Liquid", F::Vil, 4.0, M::Vil),
    grid(66, "LRM", "Layer Composite Reflectivity, Layer 2 Max", F::LayerReflectivity, 4.0, M::Reflectivity),
    grid(67, "LRM", "Layer Composite Reflectivity, AP Removed (Layer 1)", F::LayerReflectivity, 4.0, M::Reflectivity),
    grid(90, "LRM", "Layer Composite Reflectivity, Layer 3 Max", F::LayerReflectivity, 4.0, M::Reflectivity),
];

/// The units a family's values are in.
const fn units_of(family: ProductFamily) -> Units {
    match family {
        F::Reflectivity | F::CompositeReflectivity | F::LayerReflectivity => Units::Dbz,
        F::Velocity | F::StormRelativeVelocity | F::SpectrumWidth => Units::MetersPerSecond,
        F::DifferentialReflectivity => Units::Db,
        F::CorrelationCoefficient => Units::Unitless,
        F::SpecificDifferentialPhase => Units::DegreesPerKm,
        F::HydrometeorClass => Units::Category,
        F::EchoTops => Units::Kft,
        F::Vil => Units::KgPerM2,
        F::Precipitation => Units::Inches,
        F::PrecipitationRate => Units::InchesPerHour,
    }
}

const fn row(
    code: i16,
    label: &'static str,
    name: &'static str,
    family: ProductFamily,
    bin_size_km: f32,
    network: Network,
    max_field: MaxField,
) -> ProductInfo {
    let units = units_of(family);
    ProductInfo { code, label, name, family, units, shape: Shape::Radial { bin_size_km }, network, max_field }
}

/// A whole-volume grid product, `cell_km` cells.
const fn grid(
    code: i16,
    label: &'static str,
    name: &'static str,
    family: ProductFamily,
    cell_km: f32,
    max_field: MaxField,
) -> ProductInfo {
    let units = units_of(family);
    ProductInfo { code, label, name, family, units, shape: Shape::Grid { cell_km }, network: Network::Wsr88d, max_field }
}

impl ProductInfo {
    /// Whether the product is a grid ([`Shape::Grid`]).
    pub fn is_grid(&self) -> bool {
        matches!(self.shape, Shape::Grid { .. })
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
        let grids = [
            (37, F::CompositeReflectivity, 1.0),
            (38, F::CompositeReflectivity, 4.0),
            (41, F::EchoTops, 4.0),
            (57, F::Vil, 4.0),
            (66, F::LayerReflectivity, 4.0),
            (67, F::LayerReflectivity, 4.0),
            (90, F::LayerReflectivity, 4.0),
        ];
        assert_eq!(PRODUCTS.len(), expected.len() + grids.len() + 2 + 4);
        for (code, family, bin_size_km) in expected {
            let p = product_info(code).unwrap();
            assert_eq!((p.family, p.shape), (family, Shape::Radial { bin_size_km }), "product {code}");
        }
        for (code, family, cell_km) in grids {
            let p = product_info(code).unwrap();
            assert_eq!((p.family, p.shape), (family, Shape::Grid { cell_km }), "product {code}");
            assert!(p.family.is_whole_volume() && p.is_grid());
        }
        for (code, family) in [(134, F::Vil), (135, F::EchoTops)] {
            let p = product_info(code).unwrap();
            assert_eq!((p.family, p.shape, p.network), (family, Shape::Radial { bin_size_km: 1.0 }, Network::Wsr88d));
            assert!(p.family.is_whole_volume() && !p.is_grid(), "polar, but no tilt");
        }
        for (code, family) in [(170, F::Precipitation), (172, F::Precipitation), (173, F::Precipitation), (176, F::PrecipitationRate)] {
            let p = product_info(code).unwrap();
            assert_eq!((p.family, p.shape), (family, Shape::Radial { bin_size_km: 0.25 }), "product {code}");
            assert!(p.family.is_whole_volume() && !p.is_grid(), "polar, but no tilt");
        }
        assert_eq!((product_info(172).unwrap().units, product_info(176).unwrap().units), (Units::Inches, Units::InchesPerHour));
        assert_eq!(product_info(41).unwrap().units, Units::Kft);
        assert_eq!(product_info(57).unwrap().units, Units::KgPerM2);
        assert_eq!(product_info(66).unwrap().units, Units::Dbz);
        assert_eq!(product_info(65), None, "layer 1 max: stale on tgftp");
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
        assert!(ProductFamily::ALL.iter().all(|f| !f.is_whole_volume()), "no digit keys for grids");
        let more: Vec<_> = ProductFamily::WHOLE_VOLUME.iter().map(|f| f.short()).collect();
        assert_eq!(more, ["CR", "LRM", "ET", "VIL"]);
        let more: Vec<_> = ProductFamily::more().map(|f| f.display_name()).collect();
        assert_eq!(&more[4..], ["Precipitation rate", "Precipitation"]);
    }
}
