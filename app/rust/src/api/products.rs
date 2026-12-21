//! FFI surface for the product toolbar: which products a site offers, and
//! the `live://` URI for each.

use darxen_core::{
    radar::{ProductFamily, product_info::Network},
    sites,
};
use darxen_fetch::{
    ProductSpec, SourceId, Tilt,
    catalog::{self, CatalogEntry, ProductChoice, Update},
};
use flutter_rust_bridge::frb;

/// A product family (mirrors `darxen_core::radar::ProductFamily`): the
/// digit-key families in key order (`1`–`8`), then the whole-volume grids
/// and the precipitation estimates, in "More" menu order.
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
    CompositeReflectivity,
    LayerReflectivity,
    EchoTops,
    Vil,
    PrecipitationRate,
    Precipitation,
}

/// Every core family, in [`Family`] order.
fn core_families() -> impl Iterator<Item = ProductFamily> {
    ProductFamily::ALL.into_iter().chain(ProductFamily::more())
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
            ProductFamily::CompositeReflectivity => Family::CompositeReflectivity,
            ProductFamily::LayerReflectivity => Family::LayerReflectivity,
            ProductFamily::EchoTops => Family::EchoTops,
            ProductFamily::Vil => Family::Vil,
            ProductFamily::PrecipitationRate => Family::PrecipitationRate,
            ProductFamily::Precipitation => Family::Precipitation,
        }
    }
}

impl From<Family> for ProductFamily {
    fn from(f: Family) -> Self {
        core_families().nth(f as usize).expect("Family mirrors the core families")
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

/// How often a product gets a new frame (mirrors `catalog::Update`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePeriod {
    /// Every volume scan.
    Volume,
    /// Hourly: the 3-hour precipitation.
    Hourly,
    /// Daily, about 12:10Z: the 24-hour precipitation.
    Daily,
}

/// One tilt a site offers for a family: an elevation, or a pseudo-tilt
/// (TDWR's long-range scan, a grid's range or layer, a precipitation
/// period).
#[derive(Debug, Clone, PartialEq)]
pub struct TiltInfo {
    /// `x`, `y`, `z` (below 0.5°, a few sites), `0`, `a`, `1`, `b`, `2`,
    /// `3`, `lr` (TDWR long range), or for the grids `124`, `248` (CR),
    /// `ll`, `lm`, `lh` (layers) and `v` (ET, VIL, the precipitation
    /// rate), and the precipitation periods `1h`, `3h`, `24h`, `st`.
    pub id: String,
    /// The usual elevation; frames carry the real one. `None` below 0.5°,
    /// where each site has its own, and for the grids.
    pub nominal_deg: Option<f32>,
    /// What a pseudo-tilt is called: `225 nmi` (TDWR long range),
    /// `124 nmi`, `Low 0–24 kft`, `24 hours`… `None` for elevations and
    /// `v`.
    pub label: Option<String>,
    /// Whether this tilt has a super-resolution (HD) twin: WSR-88D
    /// reflectivity at every tilt from 0.5°, velocity at 0.5°–1.3°
    /// (`catalog::hd_variant`).
    pub hd_available: bool,
    /// How often the product updates, which its age is judged against.
    pub update: UpdatePeriod,
}

// Rust-side helpers only: the Dart side has its own (`radar_source_controller.dart`),
// which work on test fakes without the bridge.
impl TiltInfo {
    /// TDWR's long-range scan, which reads as a tilt with a range label.
    #[frb(ignore)]
    pub fn long_range(&self) -> bool {
        self.id == Tilt::LongRange.id()
    }

    /// A grid's variant, not an elevation.
    #[frb(ignore)]
    pub fn whole_volume(&self) -> bool {
        Tilt::from_id(&self.id).is_some_and(Tilt::is_whole_volume)
    }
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
    /// Super resolution (HD): `N0B`, `N1G`…
    pub hd: bool,
}

/// Every family, in [`Family`] order: the digit-key families, then the
/// whole-volume grids.
#[frb(sync)]
pub fn product_families() -> Vec<FamilyInfo> {
    core_families()
        .map(|f| FamilyInfo { family: f.into(), display_name: f.display_name().to_owned(), short: f.short().to_owned() })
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
        let update = CatalogEntry::for_choice(network, choice).map_or(Update::Volume, |e| e.update);
        let tilt = TiltInfo {
            id: choice.tilt.id().to_owned(),
            nominal_deg: choice.tilt.nominal_deg(network),
            label: choice.tilt.label(network).map(str::to_owned),
            hd_available: catalog::hd_variant(network, choice).is_some(),
            update: match update {
                Update::Volume => UpdatePeriod::Volume,
                Update::Hourly => UpdatePeriod::Hourly,
                Update::Daily => UpdatePeriod::Daily,
            },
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
/// by the product's alias: `live://KTBW/N1U`. With `hd`, its
/// super-resolution twin (`live://KTBW/N1G`); an error where it has none.
#[frb(sync)]
pub fn live_uri_for(icao: String, family: Family, tilt_id: String, hd: bool) -> Result<String, String> {
    let site = sites::by_icao(&icao).ok_or_else(|| format!("unknown radar site {icao}"))?;
    let tilt = Tilt::from_id(&tilt_id).ok_or_else(|| format!("unknown tilt {tilt_id:?}"))?;
    let network_name = match site.network {
        Network::Wsr88d => "WSR-88D",
        Network::Tdwr => "TDWR",
    };
    let standard = ProductChoice::new(family.into(), tilt);
    let offered = catalog::offers(site.network, &site.icao, standard);
    let choice = if hd && offered {
        catalog::hd_variant(site.network, standard).ok_or_else(|| {
            format!("{} {tilt_id} has no HD from {network_name} sites", ProductFamily::from(family).display_name())
        })?
    } else {
        standard
    };
    let spec = ProductSpec::for_choice(site.network, choice).filter(|_| offered).ok_or_else(|| {
        format!(
            "{} {} is not available from {network_name} sites",
            ProductFamily::from(family).display_name(),
            tilt_id
        )
    })?;
    let label = spec.alias().map_or_else(|| spec.name().to_ascii_uppercase(), str::to_owned);
    Ok(format!("live://{}/{label}", site.icao))
}

/// The site, family, tilt and resolution `uri` shows, if it is a catalogue
/// product.
#[frb(sync)]
pub fn product_of_uri(uri: String) -> Option<ProductRef> {
    let id = SourceId::parse_live_uri(&uri).ok()?;
    let choice = id.product().choice()?;
    // The site's own network: TDWRs share the grids' directories.
    let network = sites::by_icao(id.site()).map_or_else(|| id.product().network(), |s| s.network);
    Some(ProductRef {
        site: id.site().to_ascii_uppercase(),
        family: choice.family.into(),
        tilt_id: choice.tilt.id().to_owned(),
        tdwr: network == Network::Tdwr,
        hd: choice.high_res,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_mirror_the_core_order() {
        for (i, f) in core_families().enumerate() {
            assert_eq!(Family::from(f) as usize, i);
            assert_eq!(ProductFamily::from(Family::from(f)), f);
        }
        assert_eq!(product_families()[2].display_name, "Storm-relative velocity");
        assert_eq!(product_families().len(), 14);
        assert_eq!(product_families()[11].short, "VIL");
        assert_eq!((product_families()[12].short.as_str(), product_families()[13].short.as_str()), ("RATE", "PRECIP"));
    }

    #[test]
    fn tdwr_sites_offer_reflectivity_velocity_and_three_grids() {
        let p = available_products("TTPA".into()).unwrap();
        let families: Vec<_> = p.iter().map(|c| (c.family, c.tilts.len())).collect();
        assert_eq!(
            families,
            [(Family::Reflectivity, 4), (Family::Velocity, 3), (Family::CompositeReflectivity, 1), (Family::EchoTops, 1), (Family::Vil, 1)]
        );
        assert!(p[0].tilts[3].long_range());
        assert_eq!(p[0].tilts[3].label.as_deref(), Some("225 nmi"));
        assert_eq!(p[0].tilts[0].label, None);
        let ktbw = available_products("ktbw".into()).unwrap();
        assert_eq!(ktbw.len(), 14);
        let precip = ktbw.iter().find(|c| c.family == Family::Precipitation).unwrap();
        let periods: Vec<_> = precip.tilts.iter().map(|t| (t.id.as_str(), t.label.as_deref().unwrap(), t.update)).collect();
        assert_eq!(
            periods,
            [
                ("1h", "1 hour", UpdatePeriod::Volume),
                ("3h", "3 hours", UpdatePeriod::Hourly),
                ("24h", "24 hours", UpdatePeriod::Daily),
                ("st", "Storm total", UpdatePeriod::Volume)
            ]
        );
        assert!(precip.tilts.iter().all(TiltInfo::whole_volume));
        let rate = ktbw.iter().find(|c| c.family == Family::PrecipitationRate).unwrap();
        assert_eq!((rate.tilts.len(), rate.tilts[0].id.as_str(), rate.tilts[0].label.as_deref()), (1, "v", None));
        let labels = |f| {
            ktbw.iter().find(|c| c.family == f).unwrap().tilts.iter().map(|t| (t.id.clone(), t.label.clone())).collect::<Vec<_>>()
        };
        let some = |id: &str, l: &str| (id.to_owned(), Some(l.to_owned()));
        assert_eq!(labels(Family::CompositeReflectivity), [some("124", "124 nmi"), some("248", "248 nmi")]);
        assert_eq!(labels(Family::LayerReflectivity)[1], some("lm", "Mid 24–33 kft"));
        assert_eq!(labels(Family::EchoTops), [("v".to_owned(), None)]);
        assert!(ktbw[8].tilts[0].whole_volume() && !ktbw[0].tilts[0].whole_volume());
        assert_eq!(ktbw[0].tilts.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["0", "a", "1", "b", "2", "3"]);
        assert_eq!(ktbw[0].tilts[2].nominal_deg, Some(1.3));
        let kmax = available_products("KMAX".into()).unwrap();
        assert_eq!(kmax[0].tilts.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["x", "y", "z", "0", "a", "1", "b", "2", "3"]);
        assert_eq!(kmax[0].tilts[0].nominal_deg, None);
        assert!(available_products("XXXX".into()).is_err());
    }

    #[test]
    fn uris_round_trip() {
        let uri = |icao: &str, f, t: &str| live_uri_for(icao.into(), f, t.into(), false);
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
        assert_eq!(uri("TTPA", Family::CompositeReflectivity, "124").unwrap(), "live://TTPA/NCR");
        assert_eq!(uri("KTBW", Family::LayerReflectivity, "lh").unwrap(), "live://KTBW/NHL");
        assert!(uri("TTPA", Family::CompositeReflectivity, "248").is_err());
        assert_eq!(uri("KRTX", Family::Precipitation, "24h").unwrap(), "live://KRTX/DU6");
        assert_eq!(uri("KRTX", Family::PrecipitationRate, "v").unwrap(), "live://KRTX/DPR");
        assert!(uri("TTPA", Family::Precipitation, "1h").is_err());
        let r = product_of_uri("live://KRTX/DU3".into()).unwrap();
        assert_eq!((r.family, r.tilt_id.as_str()), (Family::Precipitation, "3h"));
        let r = product_of_uri("live://TTPA/NCR".into()).unwrap();
        assert_eq!((r.family, r.tilt_id.as_str(), r.tdwr), (Family::CompositeReflectivity, "124", true));
        let r = product_of_uri("live://KTBW/NVL".into()).unwrap();
        assert_eq!((r.family, r.tilt_id.as_str(), r.tdwr), (Family::Vil, "v", false));
    }

    #[test]
    fn hd_twins_and_their_tilts() {
        let ktbw = available_products("KTBW".into()).unwrap();
        let hd = |f| ktbw.iter().find(|c| c.family == f).unwrap().tilts.iter().map(|t| t.hd_available).collect::<Vec<_>>();
        assert_eq!(hd(Family::Reflectivity), [true; 6]);
        assert_eq!(hd(Family::Velocity), [true, true, true, false, false, false]);
        assert_eq!(hd(Family::StormRelativeVelocity), [false; 4]);
        assert_eq!(hd(Family::CompositeReflectivity), [false; 2]);
        let kmax = available_products("KMAX".into()).unwrap();
        assert!(!kmax[0].tilts[0].hd_available, "no HD below 0.5°");
        let ttpa = available_products("TTPA".into()).unwrap();
        assert!(ttpa.iter().flat_map(|c| &c.tilts).all(|t| !t.hd_available), "none on TDWR");

        let uri = |icao: &str, f, t: &str| live_uri_for(icao.into(), f, t.into(), true);
        assert_eq!(uri("KTBW", Family::Reflectivity, "0").unwrap(), "live://KTBW/N0B");
        assert_eq!(uri("KTBW", Family::Reflectivity, "b").unwrap(), "live://KTBW/NBB");
        assert_eq!(uri("KTBW", Family::Velocity, "a").unwrap(), "live://KTBW/NAG");
        assert_eq!(uri("KTBW", Family::Velocity, "2").unwrap_err(), "Velocity 2 has no HD from WSR-88D sites");
        assert!(uri("TTPA", Family::Reflectivity, "lr").is_err());
        assert!(uri("KTBW", Family::Reflectivity, "x").unwrap_err().contains("not available"));
        let r = product_of_uri("live://KTBW/N1G".into()).unwrap();
        assert_eq!((r.family, r.tilt_id.as_str(), r.hd), (Family::Velocity, "1", true));
        assert!(!product_of_uri("live://KTBW/N1U".into()).unwrap().hd);
    }
}
