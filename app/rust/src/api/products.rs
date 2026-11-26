//! FFI surface for the product toolbar: which products a site offers, and
//! the `live://` URI for each.

use darxen_core::{
    radar::{ProductFamily, product_info::Network},
    sites,
};
use darxen_fetch::{
    ProductSpec, SourceId, Tilt,
    catalog::{self, ProductChoice},
};
use flutter_rust_bridge::frb;

/// A product family (mirrors `darxen_core::radar::ProductFamily`), in
/// toolbar and key order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Reflectivity,
    Velocity,
    StormRelativeVelocity,
    SpectrumWidth,
    DifferentialReflectivity,
    CorrelationCoefficient,
    SpecificDifferentialPhase,
    HydrometeorClass,
}

impl From<ProductFamily> for Family {
    fn from(f: ProductFamily) -> Self {
        match f {
            ProductFamily::Reflectivity => Family::Reflectivity,
            ProductFamily::Velocity => Family::Velocity,
            ProductFamily::StormRelativeVelocity => Family::StormRelativeVelocity,
            ProductFamily::SpectrumWidth => Family::SpectrumWidth,
            ProductFamily::DifferentialReflectivity => Family::DifferentialReflectivity,
            ProductFamily::CorrelationCoefficient => Family::CorrelationCoefficient,
            ProductFamily::SpecificDifferentialPhase => Family::SpecificDifferentialPhase,
            ProductFamily::HydrometeorClass => Family::HydrometeorClass,
        }
    }
}

impl From<Family> for ProductFamily {
    fn from(f: Family) -> Self {
        ProductFamily::ALL[f as usize]
    }
}

/// A family's names.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyInfo {
    pub family: Family,
    /// `Storm-relative velocity`.
    pub display_name: String,
    /// `SRV`.
    pub short: String,
}

/// One tilt a site offers for a family.
#[derive(Debug, Clone, PartialEq)]
pub struct TiltInfo {
    /// `x`, `y`, `z` (below 0.5°, a few sites), `0`, `a`, `1`, `b`, `2`,
    /// `3`, or `lr` (TDWR long range).
    pub id: String,
    /// The usual elevation; frames carry the real one. `None` below 0.5°,
    /// where each site has its own.
    pub nominal_deg: Option<f32>,
    /// TDWR's long-range scan (225 nmi), labelled `Long range`.
    pub long_range: bool,
}

/// A family a site offers, with its tilts lowest first.
#[derive(Debug, Clone, PartialEq)]
pub struct ProductChoiceInfo {
    pub family: Family,
    pub tilts: Vec<TiltInfo>,
}

/// The product a `live://` URI shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ProductRef {
    /// Upper case: `KTBW`.
    pub site: String,
    pub family: Family,
    pub tilt_id: String,
    pub tdwr: bool,
}

/// Every family, in toolbar and key order.
#[frb(sync)]
pub fn product_families() -> Vec<FamilyInfo> {
    ProductFamily::ALL
        .iter()
        .map(|&f| FamilyInfo { family: f.into(), display_name: f.display_name().to_owned(), short: f.short().to_owned() })
        .collect()
}

/// The families and tilts site `icao` offers (see
/// `catalog::available_choices`): its network's, plus tilts below 0.5° at
/// the few sites that publish them.
#[frb(sync)]
pub fn available_products(icao: String) -> Result<Vec<ProductChoiceInfo>, String> {
    let site = sites::by_icao(&icao).ok_or_else(|| format!("unknown radar site {icao}"))?;
    Ok(products_at(site.network, &site.icao))
}

fn products_at(network: Network, icao: &str) -> Vec<ProductChoiceInfo> {
    let mut out: Vec<ProductChoiceInfo> = Vec::new();
    for choice in catalog::available_choices(network, icao) {
        let tilt = TiltInfo {
            id: choice.tilt.id().to_owned(),
            nominal_deg: catalog::nominal_deg(network, choice.tilt),
            long_range: choice.tilt == Tilt::LongRange,
        };
        let family = Family::from(choice.family);
        match out.last_mut() {
            Some(last) if last.family == family => last.tilts.push(tilt),
            _ => out.push(ProductChoiceInfo { family, tilts: vec![tilt] }),
        }
    }
    out
}

/// The `live://` URI for `family` at tilt `tilt_id` on site `icao`, named
/// by the product's alias: `live://KTBW/N1U`.
#[frb(sync)]
pub fn live_uri_for(icao: String, family: Family, tilt_id: String) -> Result<String, String> {
    let site = sites::by_icao(&icao).ok_or_else(|| format!("unknown radar site {icao}"))?;
    let tilt = Tilt::from_id(&tilt_id).ok_or_else(|| format!("unknown tilt {tilt_id:?}"))?;
    let choice = ProductChoice::new(family.into(), tilt);
    let offered = catalog::offers(site.network, &site.icao, choice);
    let spec = ProductSpec::for_choice(site.network, choice).filter(|_| offered).ok_or_else(|| {
        let network = match site.network {
            Network::Wsr88d => "WSR-88D",
            Network::Tdwr => "TDWR",
        };
        format!("{} {} is not available from {network} sites", ProductFamily::from(family).display_name(), tilt_id)
    })?;
    let label = spec.alias().map_or_else(|| spec.name().to_ascii_uppercase(), str::to_owned);
    Ok(format!("live://{}/{label}", site.icao))
}

/// The site, family and tilt `uri` shows, if it is a catalogue product.
#[frb(sync)]
pub fn product_of_uri(uri: String) -> Option<ProductRef> {
    let id = SourceId::parse_live_uri(&uri).ok()?;
    let choice = id.product().choice()?;
    Some(ProductRef {
        site: id.site().to_ascii_uppercase(),
        family: choice.family.into(),
        tilt_id: choice.tilt.id().to_owned(),
        tdwr: id.product().network() == Network::Tdwr,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_mirror_the_core_order() {
        for (i, f) in ProductFamily::ALL.iter().enumerate() {
            assert_eq!(Family::from(*f) as usize, i);
            assert_eq!(ProductFamily::from(Family::from(*f)), *f);
        }
        assert_eq!(product_families()[2].display_name, "Storm-relative velocity");
    }

    #[test]
    fn tdwr_sites_offer_reflectivity_and_velocity() {
        let p = available_products("TTPA".into()).unwrap();
        let families: Vec<_> = p.iter().map(|c| (c.family, c.tilts.len())).collect();
        assert_eq!(families, [(Family::Reflectivity, 4), (Family::Velocity, 3)]);
        assert!(p[0].tilts[3].long_range);
        let ktbw = available_products("ktbw".into()).unwrap();
        assert_eq!(ktbw.len(), 8);
        assert_eq!(ktbw[0].tilts.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["0", "a", "1", "b", "2", "3"]);
        assert_eq!(ktbw[0].tilts[2].nominal_deg, Some(1.3));
        let kmax = available_products("KMAX".into()).unwrap();
        assert_eq!(kmax[0].tilts.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["x", "y", "z", "0", "a", "1", "b", "2", "3"]);
        assert_eq!(kmax[0].tilts[0].nominal_deg, None);
        assert!(available_products("XXXX".into()).is_err());
    }

    #[test]
    fn uris_round_trip() {
        let uri = |icao: &str, f, t: &str| live_uri_for(icao.into(), f, t.into());
        assert_eq!(uri("KTBW", Family::Velocity, "1").unwrap(), "live://KTBW/N1U");
        assert_eq!(uri("KTBW", Family::CorrelationCoefficient, "0").unwrap(), "live://KTBW/N0C");
        assert_eq!(uri("KTBW", Family::SpectrumWidth, "0").unwrap(), "live://KTBW/NSW");
        assert_eq!(uri("TTPA", Family::Reflectivity, "lr").unwrap(), "live://TTPA/TZL");
        assert_eq!(uri("KMAX", Family::Reflectivity, "x").unwrap(), "live://KMAX/NXQ");
        assert!(uri("KTBW", Family::Reflectivity, "x").is_err(), "only at the sites that have it");
        let r = product_of_uri("live://KMAX/NXQ".into()).unwrap();
        assert_eq!((r.family, r.tilt_id.as_str()), (Family::Reflectivity, "x"));
        assert_eq!(
            uri("TTPA", Family::HydrometeorClass, "0").unwrap_err(),
            "Hydrometeor classification 0 is not available from TDWR sites"
        );
        let r = product_of_uri("live://KTBW/N1U".into()).unwrap();
        assert_eq!((r.site.as_str(), r.family, r.tilt_id.as_str(), r.tdwr), ("KTBW", Family::Velocity, "1", false));
        let r = product_of_uri("live://TTPA/TZL".into()).unwrap();
        assert_eq!((r.family, r.tilt_id.as_str(), r.tdwr), (Family::Reflectivity, "lr", true));
        assert_eq!(product_of_uri("live://KTBW/P94R0".into()).unwrap().tilt_id, "0");
        assert_eq!(product_of_uri("live://KTBW/DHR".into()), None);
        assert_eq!(product_of_uri("/some/file".into()), None);
    }
}
