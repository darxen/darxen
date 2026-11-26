//! The product catalogue: which server directory holds each product family
//! at each tilt, on each radar network.
//!
//! Directories were checked against a listing of
//! `tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/` (November 2026). The
//! super-resolution directories (`00n0b`…, `00n0g`…) exist but have not been
//! updated since 2024–25 except for a stray file, so [`available_choices`]
//! leaves them out; they stay addressable by name and alias.
//!
//! Four mountaintop radars also publish tilts below 0.5° in `x`/`y`/`z`
//! directories (`p94rx`…); only those sites offer them
//! ([`SUB_HALF_DEGREE_SITES`]).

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
}

impl Tilt {
    /// Stable id for URIs and the bridge: `x`, `y`, `z`, `0`, `a`, `1`, `b`,
    /// `2`, `3`, `lr`.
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
        }
    }

    pub fn from_id(id: &str) -> Option<Tilt> {
        Self::ALL.into_iter().find(|t| t.id().eq_ignore_ascii_case(id))
    }

    pub const ALL: [Tilt; 10] =
        [Tilt::X, Tilt::Y, Tilt::Z, Tilt::T0, Tilt::A, Tilt::T1, Tilt::B, Tilt::T2, Tilt::T3, Tilt::LongRange];

    /// One of the below-0.5° tilts, which only some sites have.
    pub fn is_sub_half_degree(self) -> bool {
        matches!(self, Tilt::X | Tilt::Y | Tilt::Z)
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
    out
}

/// The usual elevation of `tilt` on `network`; `None` below 0.5°, where
/// it differs by site.
pub fn nominal_deg(network: Network, tilt: Tilt) -> Option<f32> {
    if tilt.is_sub_half_degree() {
        return None;
    }
    let table: &[(Tilt, char, f32)] = match network {
        Network::Wsr88d => &WSR_TILTS,
        Network::Tdwr => &TDWR_TILTS,
    };
    Some(table.iter().find(|(t, ..)| *t == tilt).map_or(0.3, |&(.., deg)| deg))
}

/// The entry for `dir` (`p94r0`), if it is in the catalogue.
pub fn entry_for_dir(dir: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.dir == dir)
}

/// The entry for `choice` on `network`.
pub fn entry_for(network: Network, choice: ProductChoice) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.network == network && e.choice == choice)
}

/// Whether site `icao` on `network` publishes `choice`: it is in the
/// catalogue, and a below-0.5° tilt only at the sites that have one.
pub fn offers(network: Network, icao: &str, choice: ProductChoice) -> bool {
    entry_for(network, choice).is_some()
        && (!choice.tilt.is_sub_half_degree() || sub_half_degree_tilts(icao).contains(&choice.tilt))
}

/// What the toolbar offers at site `icao` on `network`: every family and
/// tilt the server keeps current, lowest tilt first within each family,
/// families in [`ProductFamily::ALL`] order. TDWR offers only reflectivity
/// (three tilts and the long-range scan) and velocity (three tilts); a few
/// WSR-88Ds add tilts below 0.5° ([`SUB_HALF_DEGREE_SITES`]).
pub fn available_choices(network: Network, icao: &str) -> Vec<ProductChoice> {
    let mut out: Vec<ProductChoice> = ProductFamily::ALL
        .iter()
        .flat_map(|&family| {
            CATALOG
                .iter()
                .filter(move |e| e.network == network && e.choice.family == family && !e.choice.high_res)
                .map(|e| e.choice)
        })
        .filter(|&c| offers(network, icao, c))
        .collect();
    out.sort_by_key(|c| (ProductFamily::ALL.iter().position(|f| *f == c.family), c.tilt));
    out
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
/// * a family the network lacks: velocity for storm-relative velocity and
///   spectrum width, else the default reflectivity.
pub fn closest_choice(from: Network, choice: ProductChoice, network: Network, icao: &str) -> ProductChoice {
    if from == network && offers(network, icao, choice) {
        return choice;
    }
    let family = match choice.family {
        f if CATALOG.iter().any(|e| e.network == network && e.choice.family == f) => f,
        F::StormRelativeVelocity | F::SpectrumWidth if network == Network::Tdwr => F::Velocity,
        _ => return network_default(network),
    };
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
    let angle = nominal_deg(from, choice.tilt).unwrap_or(0.5);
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
        assert!(T::X < T::Z && T::Z < T::T0 && T::A < T::T1 && T::T3 < T::LongRange, "lowest first");
    }

    #[test]
    fn directories_and_aliases_are_unique() {
        for (i, e) in CATALOG.iter().enumerate() {
            for other in &CATALOG[..i] {
                assert_ne!(e.dir, other.dir);
                assert_ne!(e.alias, other.alias);
                assert!(!(e.network == other.network && e.choice == other.choice), "{e:?}");
            }
            assert_eq!(e.dir.len(), 5, "{}", e.dir);
        }
    }

    #[test]
    fn tdwr_offers_reflectivity_and_velocity_only() {
        let c = available_choices(Network::Tdwr, "TTPA");
        let names: Vec<_> = c.iter().map(|c| (c.family.short(), c.tilt.id())).collect();
        assert_eq!(names, [("BR", "0"), ("BR", "1"), ("BR", "2"), ("BR", "lr"), ("BV", "0"), ("BV", "1"), ("BV", "2")]);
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
        assert_eq!(c.last().unwrap().family, F::HydrometeorClass);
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
        assert_eq!(entry_for(Network::Wsr88d, ProductChoice::new(F::Reflectivity, T::X)).unwrap().dir, "p94rx");
        assert_eq!(nominal_deg(Network::Wsr88d, T::X), None);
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
}
