//! The product catalogue: which server directory holds each product family
//! at each tilt, on each radar network.
//!
//! Directories were checked against a listing of
//! `tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/` (November 2026). The
//! super-resolution directories (`00n0b`…, `00n0g`…) exist but have not been
//! updated since 2024–25 except for a stray file, so [`available_choices`]
//! leaves them out; they stay addressable by name and alias.

use std::sync::LazyLock;

use darxen_core::radar::{ProductFamily, product_info::Network};

/// An elevation slot, lowest first. WSR-88D directories number their tilts
/// `0`, `a`, `1`, `b`, `2`, `3`; TDWR uses `0`–`2`, plus the long-range
/// scan as its own pseudo-tilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tilt {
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
    /// Stable id for URIs and the bridge: `0`, `a`, `1`, `b`, `2`, `3`, `lr`.
    pub fn id(self) -> &'static str {
        match self {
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
        [Tilt::T0, Tilt::A, Tilt::T1, Tilt::B, Tilt::T2, Tilt::T3, Tilt::LongRange]
            .into_iter()
            .find(|t| t.id().eq_ignore_ascii_case(id))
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
    pub nominal_deg: f32,
    /// Short name: `N0Q`, `N1U`, `TZL`…
    pub alias: &'static str,
}

use ProductFamily as F;
use Tilt as T;

/// WSR-88D tilts and their usual angles (VCPs 212 / 215).
const WSR_TILTS: [(Tilt, char, f32); 6] =
    [(T::T0, '0', 0.5), (T::A, 'a', 0.9), (T::T1, '1', 1.3), (T::B, 'b', 1.8), (T::T2, '2', 2.4), (T::T3, '3', 3.1)];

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
        for &(tilt, c, deg) in WSR_TILTS.iter().filter(|(t, ..)| tilts.contains(t)) {
            let (dir, alias) = match family {
                F::SpectrumWidth => ("p30sw".to_owned(), "NSW".to_owned()),
                _ => (format!("{prefix}{c}"), format!("N{}{letter}", alias_tilt(c))),
            };
            add(Network::Wsr88d, family, tilt, false, dir, code, deg, alias);
        }
    }
    // Super resolution: `00n<tilt>b` / `00n<tilt>g`, aliases `N<tilt>B` / `N<tilt>G`.
    for (family, suffix, code, tilts) in [
        (F::Reflectivity, 'b', 153, &[T::T0, T::A, T::T1, T::B, T::T2, T::T3][..]),
        (F::Velocity, 'g', 154, &[T::T0, T::A, T::T1][..]),
    ] {
        for &(tilt, c, deg) in WSR_TILTS.iter().filter(|(t, ..)| tilts.contains(t)) {
            let alias = format!("N{}{}", alias_tilt(c), suffix.to_ascii_uppercase());
            add(Network::Wsr88d, family, tilt, true, format!("00n{c}{suffix}"), code, deg, alias);
        }
    }
    // TDWR: `180z<tilt>` / `182v<tilt>`, aliases `TR<tilt>` / `TV<tilt>`, and
    // the long-range scan.
    for &(tilt, c, deg) in &TDWR_TILTS {
        add(Network::Tdwr, F::Reflectivity, tilt, false, format!("180z{c}"), 180, deg, format!("TR{c}"));
    }
    add(Network::Tdwr, F::Reflectivity, T::LongRange, false, "186zl".to_owned(), 186, 0.3, "TZL".to_owned());
    for &(tilt, c, deg) in &TDWR_TILTS {
        add(Network::Tdwr, F::Velocity, tilt, false, format!("182v{c}"), 182, deg, format!("TV{c}"));
    }
    out
}

/// The usual elevation of `tilt` on `network`.
pub fn nominal_deg(network: Network, tilt: Tilt) -> f32 {
    let table: &[(Tilt, char, f32)] = match network {
        Network::Wsr88d => &WSR_TILTS,
        Network::Tdwr => &TDWR_TILTS,
    };
    table.iter().find(|(t, ..)| *t == tilt).map_or(0.3, |&(.., deg)| deg)
}

/// The entry for `dir` (`p94r0`), if it is in the catalogue.
pub fn entry_for_dir(dir: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.dir == dir)
}

/// The entry for `choice` on `network`.
pub fn entry_for(network: Network, choice: ProductChoice) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.network == network && e.choice == choice)
}

/// What the toolbar offers on `network`: every family and tilt the server
/// keeps current, lowest tilt first within each family, families in
/// [`ProductFamily::ALL`] order. TDWR offers only reflectivity (three tilts
/// and the long-range scan) and velocity (three tilts).
pub fn available_choices(network: Network) -> Vec<ProductChoice> {
    let mut out: Vec<ProductChoice> = ProductFamily::ALL
        .iter()
        .flat_map(|&family| {
            CATALOG
                .iter()
                .filter(move |e| e.network == network && e.choice.family == family && !e.choice.high_res)
                .map(|e| e.choice)
        })
        .collect();
    out.sort_by_key(|c| (ProductFamily::ALL.iter().position(|f| *f == c.family), c.tilt));
    out
}

/// The default product on `network`: base reflectivity at the lowest tilt,
/// or TDWR's long-range scan, which reaches about as far as a WSR-88D.
pub fn default_choice(network: Network) -> ProductChoice {
    match network {
        Network::Wsr88d => ProductChoice::new(F::Reflectivity, T::T0),
        Network::Tdwr => ProductChoice::new(F::Reflectivity, T::LongRange),
    }
}

/// The closest product to `choice` (from `from`) that `network` offers:
/// * the same family, at the tilt nearest in angle (WSR-88D lowest
///   reflectivity ↔ TDWR long range, the networks' defaults);
/// * a family the network lacks: velocity for storm-relative velocity and
///   spectrum width, else the default reflectivity.
pub fn closest_choice(from: Network, choice: ProductChoice, network: Network) -> ProductChoice {
    if entry_for(network, choice).is_some() && from == network {
        return choice;
    }
    let family = match choice.family {
        f if CATALOG.iter().any(|e| e.network == network && e.choice.family == f) => f,
        F::StormRelativeVelocity | F::SpectrumWidth if network == Network::Tdwr => F::Velocity,
        _ => return default_choice(network),
    };
    // The networks' default reflectivity scans map to each other.
    if family == F::Reflectivity && from != network {
        let lowest = |n| (n == Network::Wsr88d && choice.tilt == T::T0) || choice.tilt == T::LongRange;
        if lowest(from) {
            return default_choice(network);
        }
    }
    let angle = nominal_deg(from, choice.tilt);
    let nearest = CATALOG
        .iter()
        .filter(|e| e.network == network && e.choice.family == family && !e.choice.high_res)
        .filter(|e| e.choice.tilt != T::LongRange)
        .min_by(|a, b| (a.nominal_deg - angle).abs().total_cmp(&(b.nominal_deg - angle).abs()));
    nearest.map_or_else(|| default_choice(network), |e| e.choice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilts_round_trip_their_ids() {
        for t in [T::T0, T::A, T::T1, T::B, T::T2, T::T3, T::LongRange] {
            assert_eq!(Tilt::from_id(t.id()), Some(t));
        }
        assert_eq!(Tilt::from_id("LR"), Some(T::LongRange));
        assert_eq!(Tilt::from_id("x"), None);
        assert!(T::A < T::T1 && T::T3 < T::LongRange, "lowest first");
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
        let c = available_choices(Network::Tdwr);
        let names: Vec<_> = c.iter().map(|c| (c.family.short(), c.tilt.id())).collect();
        assert_eq!(names, [("BR", "0"), ("BR", "1"), ("BR", "2"), ("BR", "lr"), ("BV", "0"), ("BV", "1"), ("BV", "2")]);
    }

    #[test]
    fn wsr88d_offers_every_family() {
        let c = available_choices(Network::Wsr88d);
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
    fn closest_choice_keeps_the_family_and_the_nearest_tilt() {
        let c = |f, t| ProductChoice::new(f, t);
        let (w, t) = (Network::Wsr88d, Network::Tdwr);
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
