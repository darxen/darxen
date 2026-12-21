//! The product catalogue: which server directory holds each product family
//! at each tilt, on each radar network.
//!
//! Directories were checked against a listing of
//! `tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/` (November 2026).
//!
//! Super resolution (0.25 km bins, 0.5° beams): reflectivity at the six
//! WSR-88D tilts (`00n0b`…, code 153) and velocity at the lowest three
//! (`00n0g`…, 154). tgftp's directories of these are stale, so they come
//! from the AWS bucket ([`crate::remote::AwsLevel3Remote`]); the names stay
//! tgftp's, which are also the cache's folders. [`available_choices`] lists
//! the standard products; [`hd_variant`] gives a choice's super-resolution
//! twin.
//!
//! Four mountaintop radars also publish tilts below 0.5° in `x`/`y`/`z`
//! directories (`p94rx`…); only those sites offer them
//! ([`SUB_HALF_DEGREE_SITES`]).
//!
//! The whole-volume products (composite and layer reflectivity, echo tops,
//! VIL) have no tilt: their variants are pseudo-tilts (the composite's
//! range, the layer, or [`Tilt::Volume`]). WSR-88Ds offer the digital echo
//! tops and VIL (`135et`, `134il`: 1 km polar, 1 kft steps / 256 levels);
//! TDWRs don't publish those, and keep the legacy 4 km grids (`p41et`,
//! `57vil`). TDWRs share the WSR-88D directories for the other grids they
//! publish.
//!
//! The precipitation estimates are whole-volume too: the rate has one
//! product ([`Tilt::Volume`]), and the accumulation's periods are its
//! pseudo-tilts ([`Tilt::Hour1`]…). Two of those share product code 173,
//! so entries are found by directory, never by code. Most products update
//! every volume; the 3- and 24-hour accumulations hourly and daily
//! ([`Update`]).

use std::sync::LazyLock;

use darxen_core::radar::{ProductFamily, product_info::Network};

/// An elevation slot, lowest first. WSR-88D directories number their tilts
/// `0`, `a`, `1`, `b`, `2`, `3`, with `x`, `y`, `z` below 0.5° at a few
/// sites; TDWR uses `0`–`2`, plus the long-range scan as its own pseudo-tilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tilt {
    /// Below 0.5° (−0.2° at KMAX): the lowest, at [`SUB_HALF_DEGREE_SITES`].
    X,
    Y,
    Z,
    T0,
    A,
    T1,
    B,
    T2,
    T3,
    /// TDWR long-range reflectivity (`186zl`, 225 nmi).
    LongRange,
    /// Composite reflectivity out to 124 nmi (1 km cells).
    Range124,
    /// Composite reflectivity out to 248 nmi (4 km cells).
    Range248,
    /// Layer reflectivity, low layer (0–24 kft, AP removed).
    LayerLow,
    /// Layer reflectivity, mid layer (24–33 kft).
    LayerMid,
    /// Layer reflectivity, high layer (33–60 kft).
    LayerHigh,
    /// The whole volume: echo tops, VIL and the precipitation rate, which
    /// have one product each.
    Volume,
    /// Precipitation over the last hour.
    Hour1,
    /// Precipitation over 3 hours, to the last whole hour.
    Hour3,
    /// Precipitation over the 24 hours to 12Z.
    Day,
    /// Precipitation since the storm began.
    StormTotal,
}

impl Tilt {
    /// Stable id for URIs and the bridge: `x`, `y`, `z`, `0`, `a`, `1`, `b`,
    /// `2`, `3`, `lr`, and for the grids `124`, `248`, `ll`, `lm`, `lh`,
    /// `v`, and the precipitation periods `1h`, `3h`, `24h`, `st`.
    pub fn id(self) -> &'static str {
        match self {
            Tilt::X => "x",
            Tilt::Y => "y",
            Tilt::Z => "z",
            Tilt::T0 => "0",
            Tilt::A => "a",
            Tilt::T1 => "1",
            Tilt::B => "b",
            Tilt::T2 => "2",
            Tilt::T3 => "3",
            Tilt::LongRange => "lr",
            Tilt::Range124 => "124",
            Tilt::Range248 => "248",
            Tilt::LayerLow => "ll",
            Tilt::LayerMid => "lm",
            Tilt::LayerHigh => "lh",
            Tilt::Volume => "v",
            Tilt::Hour1 => "1h",
            Tilt::Hour3 => "3h",
            Tilt::Day => "24h",
            Tilt::StormTotal => "st",
        }
    }

    pub fn from_id(id: &str) -> Option<Tilt> {
        Self::ALL.into_iter().find(|t| t.id().eq_ignore_ascii_case(id))
    }

    pub const ALL: [Tilt; 20] = [
        Tilt::X,
        Tilt::Y,
        Tilt::Z,
        Tilt::T0,
        Tilt::A,
        Tilt::T1,
        Tilt::B,
        Tilt::T2,
        Tilt::T3,
        Tilt::LongRange,
        Tilt::Range124,
        Tilt::Range248,
        Tilt::LayerLow,
        Tilt::LayerMid,
        Tilt::LayerHigh,
        Tilt::Volume,
        Tilt::Hour1,
        Tilt::Hour3,
        Tilt::Day,
        Tilt::StormTotal,
    ];

    /// One of the below-0.5° tilts, which only some sites have.
    pub fn is_sub_half_degree(self) -> bool {
        matches!(self, Tilt::X | Tilt::Y | Tilt::Z)
    }

    /// A whole-volume grid's variant, not an elevation.
    pub fn is_whole_volume(self) -> bool {
        self >= Tilt::Range124
    }

    /// How the toolbar names a pseudo-tilt: `124 nmi`, `Low 0–24 kft`;
    /// `None` for elevations (named by their angle) and [`Tilt::Volume`].
    pub fn label(self, network: Network) -> Option<&'static str> {
        match self {
            Tilt::LongRange if network == Network::Tdwr => Some("225 nmi"),
            Tilt::Range124 => Some("124 nmi"),
            Tilt::Range248 => Some("248 nmi"),
            Tilt::LayerLow => Some("Low 0–24 kft"),
            Tilt::LayerMid => Some("Mid 24–33 kft"),
            Tilt::LayerHigh => Some("High 33–60 kft"),
            Tilt::Hour1 => Some("1 hour"),
            Tilt::Hour3 => Some("3 hours"),
            Tilt::Day => Some("24 hours"),
            Tilt::StormTotal => Some("Storm total"),
            _ => None,
        }
    }
}

/// What the toolbar picks: a family, a tilt and the resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProductChoice {
    pub family: ProductFamily,
    pub tilt: Tilt,
    /// Super-resolution (0.25 km bins, 0.5° beams).
    pub high_res: bool,
}

impl ProductChoice {
    pub fn new(family: ProductFamily, tilt: Tilt) -> Self {
        ProductChoice { family, tilt, high_res: false }
    }
}

/// How often a product gets a new frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Update {
    /// Every volume scan: every product but two.
    #[default]
    Volume,
    /// About :10 past each hour: the 3-hour accumulation.
    Hourly,
    /// About 12:10Z each day: the 24-hour accumulation, whose newest frame
    /// is up to a day old by design.
    Daily,
}

/// One catalogue entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatalogEntry {
    pub network: Network,
    pub choice: ProductChoice,
    /// Directory name without `DS.`: `p94r0`.
    pub dir: &'static str,
    /// Level III product code of the files in it.
    pub code: i16,
    /// The tilt's usual elevation; the real one is in each frame's PDB.
    /// `None` below 0.5°, where each site has its own.
    pub nominal_deg: Option<f32>,
    /// Short name: `N0Q`, `N1U`, `TZL`…
    pub alias: &'static str,
    pub update: Update,
}

use ProductFamily as F;
use Tilt as T;

/// WSR-88D tilts and their usual angles (VCPs 212 / 215).
const WSR_TILTS: [(Tilt, char, f32); 6] =
    [(T::T0, '0', 0.5), (T::A, 'a', 0.9), (T::T1, '1', 1.3), (T::B, 'b', 1.8), (T::T2, '2', 2.4), (T::T3, '3', 3.1)];

/// Below-0.5° tilts: no usual angle (KMAX's `x` is −0.2°).
const SUB_HALF_TILTS: [(Tilt, char); 3] = [(T::X, 'x'), (T::Y, 'y'), (T::Z, 'z')];

/// The sites that publish below-0.5° tilts, and which ones. Checked by
/// `radar-sites --check-tgftp` (a `DS.p94rx/` listing per site); `y`/`z`
/// were empty on 2026-11-24 but exist.
pub const SUB_HALF_DEGREE_SITES: [(&str, &[Tilt]); 4] = [
    ("KFSX", &[T::X, T::Y, T::Z]),
    ("KGJX", &[T::X, T::Y, T::Z]),
    ("KMAX", &[T::X, T::Y, T::Z]),
    ("KMSX", &[T::X, T::Y, T::Z]),
];

/// The below-0.5° tilts site `icao` publishes (none at most sites).
pub fn sub_half_degree_tilts(icao: &str) -> &'static [Tilt] {
    SUB_HALF_DEGREE_SITES
        .iter()
        .find(|(site, _)| site.eq_ignore_ascii_case(icao))
        .map_or(&[], |(_, tilts)| tilts)
}

/// TDWR tilts and their usual angles (VCP 90).
const TDWR_TILTS: [(Tilt, char, f32); 3] = [(T::T0, '0', 0.3), (T::T1, '1', 1.0), (T::T2, '2', 2.7)];

/// Every catalogue entry, lowest tilt first within a family.
pub static CATALOG: LazyLock<Vec<CatalogEntry>> = LazyLock::new(build);

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn build() -> Vec<CatalogEntry> {
    let mut out = Vec::new();
    let mut add = |network, family, tilt, high_res, dir: String, code, nominal_deg, alias: String| {
        out.push(CatalogEntry {
            network,
            choice: ProductChoice { family, tilt, high_res },
            dir: leak(dir),
            code,
            nominal_deg,
            alias: leak(alias),
            update: Update::Volume,
        });
    };
    let alias_tilt = |c: char| c.to_ascii_uppercase();
    // WSR-88D: `<prefix><tilt>` directories, NWS-style `N<tilt><letter>` aliases.
    // The families with below-0.5° directories (2026-11-20 listing).
    let sub_half = [F::Reflectivity, F::Velocity, F::DifferentialReflectivity, F::CorrelationCoefficient,
        F::SpecificDifferentialPhase, F::HydrometeorClass];
    let wsr: [(ProductFamily, &str, i16, char, &[Tilt]); 8] = [
        (F::Reflectivity, "p94r", 94, 'Q', &[T::T0, T::A, T::T1, T::B, T::T2, T::T3]),
        (F::Velocity, "p99v", 99, 'U', &[T::T0, T::A, T::T1, T::B, T::T2, T::T3]),
        (F::StormRelativeVelocity, "56rm", 56, 'S', &[T::T0, T::T1, T::T2, T::T3]),
        (F::SpectrumWidth, "", 30, 'W', &[T::T0]),
        (F::DifferentialReflectivity, "159x", 159, 'X', &[T::T0, T::A, T::T1, T::B, T::T2, T::T3]),
        (F::CorrelationCoefficient, "161c", 161, 'C', &[T::T0, T::A, T::T1, T::B, T::T2, T::T3]),
        (F::SpecificDifferentialPhase, "163k", 163, 'K', &[T::T0, T::A, T::T1, T::B, T::T2, T::T3]),
        (F::HydrometeorClass, "165h", 165, 'H', &[T::T0, T::A, T::T1, T::B, T::T2, T::T3]),
    ];
    for (family, prefix, code, letter, tilts) in wsr {
        if sub_half.contains(&family) {
            for (tilt, c) in SUB_HALF_TILTS {
                let alias = format!("N{}{letter}", alias_tilt(c));
                add(Network::Wsr88d, family, tilt, false, format!("{prefix}{c}"), code, None, alias);
            }
        }
        for &(tilt, c, deg) in WSR_TILTS.iter().filter(|(t, ..)| tilts.contains(t)) {
            let (dir, alias) = match family {
                F::SpectrumWidth => ("p30sw".to_owned(), "NSW".to_owned()),
                _ => (format!("{prefix}{c}"), format!("N{}{letter}", alias_tilt(c))),
            };
            add(Network::Wsr88d, family, tilt, false, dir, code, Some(deg), alias);
        }
    }
    // Super resolution: `00n<tilt>b` / `00n<tilt>g`, aliases `N<tilt>B` / `N<tilt>G`.
    for (family, suffix, code, tilts) in [
        (F::Reflectivity, 'b', 153, &[T::T0, T::A, T::T1, T::B, T::T2, T::T3][..]),
        (F::Velocity, 'g', 154, &[T::T0, T::A, T::T1][..]),
    ] {
        for &(tilt, c, deg) in WSR_TILTS.iter().filter(|(t, ..)| tilts.contains(t)) {
            let alias = format!("N{}{}", alias_tilt(c), suffix.to_ascii_uppercase());
            add(Network::Wsr88d, family, tilt, true, format!("00n{c}{suffix}"), code, Some(deg), alias);
        }
    }
    // TDWR: `180z<tilt>` / `182v<tilt>`, aliases `TR<tilt>` / `TV<tilt>`, and
    // the long-range scan.
    for &(tilt, c, deg) in &TDWR_TILTS {
        add(Network::Tdwr, F::Reflectivity, tilt, false, format!("180z{c}"), 180, Some(deg), format!("TR{c}"));
    }
    add(Network::Tdwr, F::Reflectivity, T::LongRange, false, "186zl".to_owned(), 186, Some(0.3), "TZL".to_owned());
    for &(tilt, c, deg) in &TDWR_TILTS {
        add(Network::Tdwr, F::Velocity, tilt, false, format!("182v{c}"), 182, Some(deg), format!("TV{c}"));
    }
    // The whole-volume products. TDWRs publish CR 124, ET and VIL in the
    // same directories (2026-11-30: 49 of them; the layers and CR 248 at
    // 1–5). WSR-88Ds take the digital echo tops and VIL (135, 134), which
    // TDWRs lack: the legacy grids are TDWR-only.
    type Networks = &'static [Network];
    let (wsr, tdwr, both): (Networks, Networks, Networks) =
        (&[Network::Wsr88d], &[Network::Tdwr], &[Network::Wsr88d, Network::Tdwr]);
    let volume: [(ProductFamily, Tilt, &str, i16, &str, Networks); 9] = [
        (F::CompositeReflectivity, T::Range124, "p37cr", 37, "NCR", both),
        (F::CompositeReflectivity, T::Range248, "p38cr", 38, "NCZ", wsr),
        (F::LayerReflectivity, T::LayerLow, "67apr", 67, "NLA", wsr),
        (F::LayerReflectivity, T::LayerMid, "66lrm", 66, "NML", wsr),
        (F::LayerReflectivity, T::LayerHigh, "90lrm", 90, "NHL", wsr),
        (F::EchoTops, T::Volume, "135et", 135, "EET", wsr),
        (F::EchoTops, T::Volume, "p41et", 41, "NET", tdwr),
        (F::Vil, T::Volume, "134il", 134, "DVL", wsr),
        (F::Vil, T::Volume, "57vil", 57, "NVL", tdwr),
    ];
    for (family, tilt, dir, code, alias, networks) in volume {
        for &network in networks {
            add(network, family, tilt, false, dir.to_owned(), code, None, alias.to_owned());
        }
    }
    // The dual-pol precipitation estimates, at every WSR-88D and no TDWR.
    // DU3 and DU6 are both code 173, the user-selectable accumulation; their
    // periods come from their headers.
    let precipitation: [(ProductFamily, Tilt, &str, i16, &str); 5] = [
        (F::PrecipitationRate, T::Volume, "176pr", 176, "DPR"),
        (F::Precipitation, T::Hour1, "170aa", 170, "DAA"),
        (F::Precipitation, T::Hour3, "173u1", 173, "DU3"),
        (F::Precipitation, T::Day, "173u3", 173, "DU6"),
        (F::Precipitation, T::StormTotal, "172dt", 172, "DTA"),
    ];
    for (family, tilt, dir, code, alias) in precipitation {
        add(Network::Wsr88d, family, tilt, false, dir.to_owned(), code, None, alias.to_owned());
    }
    for e in &mut out {
        e.update = match e.choice.tilt {
            T::Hour3 => Update::Hourly,
            T::Day => Update::Daily,
            _ => Update::Volume,
        };
    }
    out
}

/// Families in toolbar order: the digit-key families, then the
/// whole-volume grids and the precipitation estimates.
fn family_order(family: ProductFamily) -> usize {
    ProductFamily::ALL.into_iter().chain(ProductFamily::more()).position(|f| f == family).unwrap_or(usize::MAX)
}

impl Tilt {
    /// The usual elevation on `network`; `None` below 0.5°, where it
    /// differs by site, and for the whole-volume grids.
    pub fn nominal_deg(self, network: Network) -> Option<f32> {
        if self.is_sub_half_degree() || self.is_whole_volume() {
            return None;
        }
        let table: &[(Tilt, char, f32)] = match network {
            Network::Wsr88d => &WSR_TILTS,
            Network::Tdwr => &TDWR_TILTS,
        };
        Some(table.iter().find(|(t, ..)| *t == self).map_or(0.3, |&(.., deg)| deg))
    }
}

impl CatalogEntry {
    /// The entry for `dir` (`p94r0`), if it is in the catalogue. A directory
    /// both networks share gives its WSR-88D entry (the same product).
    pub fn for_dir(dir: &str) -> Option<&'static CatalogEntry> {
        CATALOG.iter().find(|e| e.dir == dir)
    }

    /// The entry for `choice` on `network`.
    pub fn for_choice(network: Network, choice: ProductChoice) -> Option<&'static CatalogEntry> {
        CATALOG.iter().find(|e| e.network == network && e.choice == choice)
    }
}

/// Whether site `icao` on `network` publishes `choice`: it is in the
/// catalogue, and a below-0.5° tilt only at the sites that have one.
pub fn offers(network: Network, icao: &str, choice: ProductChoice) -> bool {
    CatalogEntry::for_choice(network, choice).is_some()
        && (!choice.tilt.is_sub_half_degree() || sub_half_degree_tilts(icao).contains(&choice.tilt))
}

/// What the toolbar offers at site `icao` on `network`: every family and
/// tilt the server keeps current, lowest tilt first within each family,
/// families in [`ProductFamily::ALL`] order, then the whole-volume grids
/// ([`ProductFamily::more`]). TDWR offers reflectivity (three tilts
/// and the long-range scan), velocity (three tilts), CR 124, ET and VIL; a
/// few WSR-88Ds add tilts below 0.5° ([`SUB_HALF_DEGREE_SITES`]).
pub fn available_choices(network: Network, icao: &str) -> Vec<ProductChoice> {
    let mut out: Vec<ProductChoice> = ProductFamily::ALL
        .into_iter()
        .chain(ProductFamily::more())
        .flat_map(|family| {
            CATALOG
                .iter()
                .filter(move |e| e.network == network && e.choice.family == family && !e.choice.high_res)
                .map(|e| e.choice)
        })
        .filter(|&c| offers(network, icao, c))
        .collect();
    out.sort_by_key(|c| (family_order(c.family), c.tilt));
    out
}

/// The super-resolution twin of `choice` on `network`: the same family
/// and tilt with [`ProductChoice::high_res`]. Only WSR-88D reflectivity
/// (tilts 0, a, 1, b, 2, 3) and velocity (0, a, 1) have one; `None` for
/// everything else, TDWR included. A choice already high-res is its own.
pub fn hd_variant(network: Network, choice: ProductChoice) -> Option<ProductChoice> {
    let hd = ProductChoice { high_res: true, ..choice };
    CatalogEntry::for_choice(network, hd).map(|e| e.choice)
}

/// The standard twin of `choice`: itself without [`ProductChoice::high_res`].
pub fn standard_variant(choice: ProductChoice) -> ProductChoice {
    ProductChoice { high_res: false, ..choice }
}

/// The default product at site `icao` on `network`: base reflectivity at
/// the lowest tilt (below 0.5° where the site has one), or TDWR's
/// long-range scan, which reaches about as far as a WSR-88D.
pub fn default_choice(network: Network, icao: &str) -> ProductChoice {
    match sub_half_degree_tilts(icao).first() {
        Some(&lowest) if network == Network::Wsr88d => ProductChoice::new(F::Reflectivity, lowest),
        _ => network_default(network),
    }
}

/// [`default_choice`] at a site without tilts below 0.5°.
fn network_default(network: Network) -> ProductChoice {
    match network {
        Network::Wsr88d => ProductChoice::new(F::Reflectivity, T::T0),
        Network::Tdwr => ProductChoice::new(F::Reflectivity, T::LongRange),
    }
}

/// The closest product to `choice` (from `from`) that site `icao` on
/// `network` offers:
/// * the same family, at the tilt nearest in angle (WSR-88D lowest
///   reflectivity ↔ TDWR long range, the networks' defaults);
/// * a below-0.5° tilt the site lacks: the same family at 0.5°. Arriving at
///   a site that has one keeps 0.5°: only [`default_choice`] picks it;
/// * a grid: the same one, else its family's first variant (CR 248 → CR
///   124 on a TDWR);
/// * a family the network lacks: velocity for storm-relative velocity and
///   spectrum width, else the default reflectivity.
pub fn closest_choice(from: Network, choice: ProductChoice, network: Network, icao: &str) -> ProductChoice {
    if (from == network || choice.family.is_whole_volume()) && offers(network, icao, choice) {
        return choice;
    }
    let family = match choice.family {
        f if CATALOG.iter().any(|e| e.network == network && e.choice.family == f) => f,
        F::StormRelativeVelocity | F::SpectrumWidth if network == Network::Tdwr => F::Velocity,
        _ => return network_default(network),
    };
    if family.is_whole_volume() {
        return CATALOG
            .iter()
            .find(|e| e.network == network && e.choice.family == family && offers(network, icao, e.choice))
            .map_or_else(|| network_default(network), |e| e.choice);
    }
    // The networks' default reflectivity scans map to each other.
    if family == F::Reflectivity && from != network {
        let lowest = |n| {
            (n == Network::Wsr88d && (choice.tilt == T::T0 || choice.tilt.is_sub_half_degree()))
                || choice.tilt == T::LongRange
        };
        if lowest(from) {
            return network_default(network);
        }
    }
    // Below 0.5° counts as 0.5° when looking for the nearest.
    let angle = choice.tilt.nominal_deg(from).unwrap_or(0.5);
    let nearest = CATALOG
        .iter()
        .filter(|e| e.network == network && e.choice.family == family && !e.choice.high_res)
        .filter(|e| e.choice.tilt != T::LongRange && offers(network, icao, e.choice))
        .filter_map(|e| e.nominal_deg.map(|deg| (e, (deg - angle).abs())))
        .min_by(|(_, a), (_, b)| a.total_cmp(b));
    nearest.map_or_else(|| network_default(network), |(e, _)| e.choice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilts_round_trip_their_ids() {
        for t in Tilt::ALL {
            assert_eq!(Tilt::from_id(t.id()), Some(t));
        }
        assert_eq!(Tilt::from_id("LR"), Some(T::LongRange));
        assert_eq!(Tilt::from_id("X"), Some(T::X));
        assert_eq!(Tilt::from_id("q"), None);
        assert_eq!(Tilt::from_id("124"), Some(T::Range124));
        assert!(T::LongRange < T::Range124 && !T::LongRange.is_whole_volume() && T::Volume.is_whole_volume());
        assert!(T::X < T::Z && T::Z < T::T0 && T::A < T::T1 && T::T3 < T::LongRange, "lowest first");
    }

    #[test]
    fn directories_and_aliases_are_unique() {
        for (i, e) in CATALOG.iter().enumerate() {
            for other in &CATALOG[..i] {
                if e.dir == other.dir {
                    // A grid both networks publish: one product, one name.
                    assert_ne!(e.network, other.network, "{e:?}");
                    assert_eq!((e.choice, e.code, e.alias), (other.choice, other.code, other.alias));
                    continue;
                }
                assert_ne!(e.alias, other.alias);
                assert!(!(e.network == other.network && e.choice == other.choice), "{e:?}");
            }
            assert_eq!(e.dir.len(), 5, "{}", e.dir);
        }
    }

    #[test]
    fn tdwr_offers_reflectivity_velocity_and_three_grids() {
        let c = available_choices(Network::Tdwr, "TTPA");
        let names: Vec<_> = c.iter().map(|c| (c.family.short(), c.tilt.id())).collect();
        assert_eq!(
            names,
            [
                ("BR", "0"),
                ("BR", "1"),
                ("BR", "2"),
                ("BR", "lr"),
                ("BV", "0"),
                ("BV", "1"),
                ("BV", "2"),
                ("CR", "124"),
                ("ET", "v"),
                ("VIL", "v")
            ]
        );
    }

    #[test]
    fn wsr88d_offers_the_whole_volume_grids() {
        let c = available_choices(Network::Wsr88d, "KTBW");
        let grids: Vec<_> =
            c.iter().filter(|c| c.family.is_whole_volume()).map(|c| (c.family.short(), c.tilt.id())).collect();
        assert_eq!(
            grids,
            [
                ("CR", "124"),
                ("CR", "248"),
                ("LRM", "ll"),
                ("LRM", "lm"),
                ("LRM", "lh"),
                ("ET", "v"),
                ("VIL", "v"),
                ("RATE", "v"),
                ("PRECIP", "1h"),
                ("PRECIP", "3h"),
                ("PRECIP", "24h"),
                ("PRECIP", "st")
            ]
        );
        assert!(CATALOG.iter().all(|e| e.code != 65), "layer 1 max (00nll) is stale");
        let cr = ProductChoice::new(F::CompositeReflectivity, T::Range124);
        assert_eq!(CatalogEntry::for_choice(Network::Tdwr, cr).unwrap().dir, "p37cr");
        assert_eq!(CatalogEntry::for_dir("57vil").unwrap().alias, "NVL");
        // The digital echo tops and VIL at a WSR-88D; the legacy grids at a TDWR.
        let dir = |network, family| CatalogEntry::for_choice(network, ProductChoice::new(family, T::Volume)).unwrap();
        let (et, vil) = (dir(Network::Wsr88d, F::EchoTops), dir(Network::Wsr88d, F::Vil));
        assert_eq!((et.dir, et.code, et.alias), ("135et", 135, "EET"));
        assert_eq!((vil.dir, vil.code, vil.alias), ("134il", 134, "DVL"));
        assert_eq!((dir(Network::Tdwr, F::EchoTops).dir, dir(Network::Tdwr, F::Vil).dir), ("p41et", "57vil"));
        assert_eq!(T::Volume.nominal_deg(Network::Wsr88d), None);
        assert_eq!(T::LayerMid.label(Network::Wsr88d), Some("Mid 24–33 kft"));
        assert_eq!(T::LongRange.label(Network::Tdwr), Some("225 nmi"));
        assert_eq!((T::Volume.label(Network::Wsr88d), T::T0.label(Network::Wsr88d)), (None, None));
    }

    #[test]
    fn grids_keep_their_variant_across_networks() {
        let c = |f, t| ProductChoice::new(f, t);
        let (w, t) = (Network::Wsr88d, Network::Tdwr);
        let cr = |tilt| c(F::CompositeReflectivity, tilt);
        assert_eq!(closest_choice(w, cr(T::Range124), t, "TTPA"), cr(T::Range124));
        assert_eq!(closest_choice(w, cr(T::Range248), t, "TTPA"), cr(T::Range124), "no CR 248 on TDWR");
        assert_eq!(closest_choice(t, c(F::EchoTops, T::Volume), w, "KTBW"), c(F::EchoTops, T::Volume));
        assert_eq!(closest_choice(w, c(F::LayerReflectivity, T::LayerMid), t, "TTPA"), network_default(t));
    }

    #[test]
    fn wsr88d_offers_every_family() {
        let c = available_choices(Network::Wsr88d, "KTBW");
        assert!(c.iter().all(|c| !c.high_res));
        let tilts = |f| c.iter().filter(|c| c.family == f).map(|c| c.tilt.id()).collect::<Vec<_>>();
        assert_eq!(tilts(F::Reflectivity), ["0", "a", "1", "b", "2", "3"]);
        assert_eq!(tilts(F::StormRelativeVelocity), ["0", "1", "2", "3"]);
        assert_eq!(tilts(F::SpectrumWidth), ["0"]);
        assert_eq!(tilts(F::HydrometeorClass).len(), 6);
        assert_eq!(c.first().unwrap().family, F::Reflectivity);
        assert_eq!(c.last().unwrap().family, F::Precipitation, "the whole-volume products come last");
    }

    #[test]
    fn four_sites_offer_tilts_below_half_a_degree() {
        let kmax = available_choices(Network::Wsr88d, "KMAX");
        let tilts = |c: &[ProductChoice], f| c.iter().filter(|c| c.family == f).map(|c| c.tilt.id()).collect::<Vec<_>>();
        assert_eq!(tilts(&kmax, F::Reflectivity), ["x", "y", "z", "0", "a", "1", "b", "2", "3"]);
        assert_eq!(tilts(&kmax, F::StormRelativeVelocity), ["0", "1", "2", "3"], "no SRV below 0.5°");
        assert_eq!(tilts(&kmax, F::SpectrumWidth), ["0"]);
        assert!(available_choices(Network::Wsr88d, "ktbw").iter().all(|c| !c.tilt.is_sub_half_degree()));
        for site in ["KFSX", "KGJX", "kmax", "KMSX"] {
            assert_eq!(sub_half_degree_tilts(site), [T::X, T::Y, T::Z]);
        }
        let sub_half = CatalogEntry::for_choice(Network::Wsr88d, ProductChoice::new(F::Reflectivity, T::X));
        assert_eq!(sub_half.unwrap().dir, "p94rx");
        assert_eq!(T::X.nominal_deg(Network::Wsr88d), None);
    }

    #[test]
    fn the_default_is_the_lowest_tilt() {
        let c = |f, t| ProductChoice::new(f, t);
        assert_eq!(default_choice(Network::Wsr88d, "KMAX"), c(F::Reflectivity, T::X));
        assert_eq!(default_choice(Network::Wsr88d, "KTBW"), c(F::Reflectivity, T::T0));
        assert_eq!(default_choice(Network::Tdwr, "TTPA"), c(F::Reflectivity, T::LongRange));
    }

    #[test]
    fn below_half_a_degree_falls_back_to_half_a_degree() {
        let c = |f, t| ProductChoice::new(f, t);
        let (w, t) = (Network::Wsr88d, Network::Tdwr);
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::X), w, "KTBW"), c(F::Reflectivity, T::T0));
        assert_eq!(closest_choice(w, c(F::Velocity, T::Y), w, "KTBW"), c(F::Velocity, T::T0));
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::X), w, "KMSX"), c(F::Reflectivity, T::X), "kept");
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::T0), w, "KMAX"), c(F::Reflectivity, T::T0), "kept");
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::X), t, "TTPA"), c(F::Reflectivity, T::LongRange));
        assert_eq!(closest_choice(w, c(F::Velocity, T::X), t, "TTPA"), c(F::Velocity, T::T0));
        assert_eq!(closest_choice(t, c(F::Reflectivity, T::LongRange), w, "KMAX"), c(F::Reflectivity, T::T0));
    }

    #[test]
    fn closest_choice_keeps_the_family_and_the_nearest_tilt() {
        let c = |f, t| ProductChoice::new(f, t);
        let (w, t) = (Network::Wsr88d, Network::Tdwr);
        let closest_choice = |from, choice, network| {
            let site = if network == w { "KTBW" } else { "TTPA" };
            closest_choice(from, choice, network, site)
        };
        let default_choice = network_default;
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::T0), t), c(F::Reflectivity, T::LongRange));
        assert_eq!(closest_choice(t, c(F::Reflectivity, T::LongRange), w), c(F::Reflectivity, T::T0));
        assert_eq!(closest_choice(t, c(F::Reflectivity, T::T0), w), c(F::Reflectivity, T::T0), "0.3° → 0.5°");
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::T1), t), c(F::Reflectivity, T::T1), "1.3° → 1.0°");
        assert_eq!(closest_choice(w, c(F::Reflectivity, T::T3), t), c(F::Reflectivity, T::T2), "3.1° → 2.7°");
        assert_eq!(closest_choice(t, c(F::Velocity, T::T2), w), c(F::Velocity, T::T2), "2.7° → 2.4°");
        assert_eq!(closest_choice(w, c(F::Velocity, T::A), t), c(F::Velocity, T::T1), "0.9° → 1.0°");
        assert_eq!(closest_choice(w, c(F::StormRelativeVelocity, T::T0), t), c(F::Velocity, T::T0));
        assert_eq!(closest_choice(w, c(F::CorrelationCoefficient, T::T0), t), default_choice(t));
        assert_eq!(closest_choice(w, c(F::CorrelationCoefficient, T::B), w), c(F::CorrelationCoefficient, T::B));
    }

    #[test]
    fn hd_variants_cover_reflectivity_and_low_velocity() {
        let (w, t) = (Network::Wsr88d, Network::Tdwr);
        let hd = |n, f, tilt| hd_variant(n, ProductChoice::new(f, tilt)).map(|c| CatalogEntry::for_choice(n, c).unwrap().dir);
        let r: Vec<_> = [T::T0, T::A, T::T1, T::B, T::T2, T::T3].iter().map(|&tilt| hd(w, F::Reflectivity, tilt)).collect();
        assert_eq!(r, [Some("00n0b"), Some("00nab"), Some("00n1b"), Some("00nbb"), Some("00n2b"), Some("00n3b")]);
        let v: Vec<_> = [T::T0, T::A, T::T1, T::B, T::T2, T::T3].iter().map(|&tilt| hd(w, F::Velocity, tilt)).collect();
        assert_eq!(v, [Some("00n0g"), Some("00nag"), Some("00n1g"), None, None, None]);
        for family in [F::StormRelativeVelocity, F::SpectrumWidth, F::DifferentialReflectivity, F::HydrometeorClass] {
            assert_eq!(hd(w, family, T::T0), None, "{family:?}");
        }
        assert_eq!(hd(w, F::Reflectivity, T::X), None, "below 0.5°");
        assert_eq!(hd(w, F::CompositeReflectivity, T::Range124), None);
        assert_eq!(hd(w, F::EchoTops, T::Volume), None);
        for tilt in [T::T0, T::T1, T::T2, T::LongRange] {
            assert_eq!(hd(t, F::Reflectivity, tilt), None, "TDWR");
            assert_eq!(hd(t, F::Velocity, tilt), None, "TDWR");
        }
        let n0b = hd_variant(w, ProductChoice::new(F::Reflectivity, T::T0)).unwrap();
        assert!(n0b.high_res);
        assert_eq!(hd_variant(w, n0b), Some(n0b));
        assert_eq!(standard_variant(n0b), ProductChoice::new(F::Reflectivity, T::T0));
        assert_eq!(CatalogEntry::for_dir("00n1g").unwrap().code, 154);
        assert!(crate::ProductSpec::parse("N0B").unwrap().is_high_res());
        assert!(!crate::ProductSpec::parse("N0Q").unwrap().is_high_res());
    }

    #[test]
    fn precipitation_is_by_directory_and_period() {
        let w = Network::Wsr88d;
        let entry = |f, t| CatalogEntry::for_choice(w, ProductChoice::new(f, t)).unwrap();
        let rows: Vec<_> = [
            entry(F::PrecipitationRate, T::Volume),
            entry(F::Precipitation, T::Hour1),
            entry(F::Precipitation, T::Hour3),
            entry(F::Precipitation, T::Day),
            entry(F::Precipitation, T::StormTotal),
        ]
        .iter()
        .map(|e| (e.dir, e.code, e.alias, e.update))
        .collect();
        assert_eq!(
            rows,
            [
                ("176pr", 176, "DPR", Update::Volume),
                ("170aa", 170, "DAA", Update::Volume),
                ("173u1", 173, "DU3", Update::Hourly),
                ("173u3", 173, "DU6", Update::Daily),
                ("172dt", 172, "DTA", Update::Volume),
            ]
        );
        // The shared code 173: each directory maps back to its own entry.
        assert_eq!(CatalogEntry::for_dir("173u1").unwrap().choice.tilt, T::Hour3);
        assert_eq!(CatalogEntry::for_dir("173u3").unwrap().choice.tilt, T::Day);
        let labels: Vec<_> = [T::Hour1, T::Hour3, T::Day, T::StormTotal].iter().map(|t| t.label(w).unwrap()).collect();
        assert_eq!(labels, ["1 hour", "3 hours", "24 hours", "Storm total"]);
        assert!(T::StormTotal.is_whole_volume() && T::Day.nominal_deg(w).is_none());
        // Every WSR-88D, no TDWR.
        let families = |n, site| {
            available_choices(n, site).iter().filter(|c| ProductFamily::PRECIPITATION.contains(&c.family)).count()
        };
        assert_eq!((families(w, "KTBW"), families(w, "TJUA"), families(Network::Tdwr, "TTPA")), (5, 5, 0));
        let du6 = ProductChoice::new(F::Precipitation, T::Day);
        assert_eq!(closest_choice(w, du6, Network::Tdwr, "TTPA"), network_default(Network::Tdwr));
        assert_eq!(closest_choice(w, du6, w, "KRTX"), du6);
    }
}
