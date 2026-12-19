//! Radar site and product addressing on `tgftp.nws.noaa.gov`.

use std::fmt;

use darxen_core::radar::product_info::Network;

use crate::{
    FetchError,
    catalog::{self, CatalogEntry, ProductChoice},
};

/// Prefix for live-data URIs: `live://<site>[/<product>]`.
pub const LIVE_URI_SCHEME: &str = "live://";

/// Root of the Level III tree on the NWS Telecommunications Gateway.
pub const RADAR_ROOT: &str = "/SL.us008001/DF.of/DC.radar";

/// Short names outside the catalogue (whose own aliases, `N0Q`, `N1U`,
/// `TZL`…, come from [`catalog::CATALOG`]), and their RPG directories.
const EXTRA_ALIASES: [(&str, &str); 11] = [
    ("P94R0", "p94r0"),
    ("P99V0", "p99v0"),
    ("N0R", "p19r0"),   // base reflectivity, 16 levels (no longer on tgftp)
    ("N0V", "p27v0"),   // base velocity, 16 levels (no longer on tgftp)
    ("DHR", "32dhr"),   // digital hybrid scan reflectivity
    ("FTM", "75ftm"),   // free text message (outage notices)
    ("GSM", "p2gsm"),   // general status message
    ("NST", "58sti"),   // storm tracking information
    ("NHI", "p59hi"),   // hail index
    ("NMD", "141md"),   // mesocyclone detection
    ("NTV", "61tvs"),   // tornado vortex signature
];

/// Product codes of directories outside the catalogue.
const EXTRA_CODES: [(&str, i16); 9] = [
    ("p19r0", 19),
    ("p27v0", 27),
    ("32dhr", 32),
    ("75ftm", 75),
    ("p2gsm", 2),
    ("58sti", 58),
    ("p59hi", 59),
    ("141md", 141),
    ("61tvs", 61),
];

/// The storm-cell overlays' directories (58 STI, 59 HI, 141 MD, 61 TVS),
/// in that order. WSR-88D only; not product choices.
pub const STORM_DIRS: [&str; 4] = ["58sti", "p59hi", "141md", "61tvs"];

/// Every alias and its directory: the catalogue's, then the extras.
fn aliases() -> impl Iterator<Item = (&'static str, &'static str)> {
    catalog::CATALOG.iter().map(|e| (e.alias, e.dir)).chain(EXTRA_ALIASES)
}

/// Which network a product directory belongs to: TDWR directories start
/// with `18`.
fn directory_network(name: &str) -> Network {
    if name.starts_with("18") { Network::Tdwr } else { Network::Wsr88d }
}

/// A Level III product directory such as `DS.p94r0`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProductSpec {
    /// The part after `DS.`, lower case: `p94r0`.
    name: String,
}

impl ProductSpec {
    /// Digital base reflectivity (`DS.p94r0`), the default product.
    pub fn base_reflectivity() -> Self {
        ProductSpec { name: "p94r0".to_owned() }
    }

    /// Accepts an RPG directory (`DS.p94r0`, any case), its bare name
    /// (`p94r0`), or an alias (`N0Q`, `N1U`, `N0S`, `NSW`, `N0X`, `N0C`,
    /// `N0K`, `N0H`, `N0B`, `TR0`, `TZL`, `TV0`, `P94R0`, …).
    pub fn parse(product: &str) -> Result<Self, FetchError> {
        let trimmed = product.trim();
        if let Some((_, name)) = aliases().find(|(alias, _)| alias.eq_ignore_ascii_case(trimmed)) {
            return Ok(ProductSpec { name: name.to_owned() });
        }
        let name = match trimmed.get(..3) {
            Some(prefix) if prefix.eq_ignore_ascii_case("DS.") => &trimmed[3..],
            _ => trimmed,
        };
        // RPG directory names are five letters and digits; anything else
        // could not be a directory on the server (and must not reach a path).
        if name.len() == 5 && name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            Ok(ProductSpec { name: name.to_ascii_lowercase() })
        } else {
            Err(FetchError::InvalidProduct(product.to_owned()))
        }
    }

    /// The server directory: `DS.p94r0`.
    pub fn dir(&self) -> String {
        format!("DS.{}", self.name)
    }

    /// The radar's free text messages (`DS.75ftm`): outage notices.
    pub fn free_text() -> Self {
        ProductSpec { name: "75ftm".to_owned() }
    }

    /// The radar's General Status Messages (`DS.p2gsm`).
    pub fn general_status() -> Self {
        ProductSpec { name: "p2gsm".to_owned() }
    }

    /// Whether this is a status directory ([`free_text`](Self::free_text)
    /// or [`general_status`](Self::general_status)) rather than radar data.
    /// Neither is in the catalogue: nobody picks them as a product.
    pub fn is_status(&self) -> bool {
        matches!(self.name.as_str(), "75ftm" | "p2gsm")
    }

    /// Whether this is one of the storm-cell overlays ([`STORM_DIRS`]).
    pub fn is_storm(&self) -> bool {
        STORM_DIRS.contains(&self.name.as_str())
    }

    /// Absolute server directory, with a trailing slash:
    /// `/SL.us008001/DF.of/DC.radar/DS.75ftm/`.
    pub fn remote_dir(&self) -> String {
        format!("{RADAR_ROOT}/{}/", self.dir())
    }

    /// The directory name without `DS.`: `p94r0`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The short name for this directory, if it has one: `N0Q` for `p94r0`,
    /// `TR0` for `180z0`.
    pub fn alias(&self) -> Option<&'static str> {
        aliases()
            .find(|(alias, name)| *name == self.name && !alias.eq_ignore_ascii_case(name))
            .map(|(alias, _)| alias)
    }

    /// The directory for `choice` on `network`, if the catalogue has one.
    pub fn for_choice(network: Network, choice: ProductChoice) -> Option<Self> {
        CatalogEntry::for_choice(network, choice).map(|e| ProductSpec { name: e.dir.to_owned() })
    }

    /// The family, tilt and resolution of this directory, if it is in the
    /// catalogue. The 16-level `p19r0` / `p27v0` count as lowest-tilt
    /// reflectivity and velocity.
    pub fn choice(&self) -> Option<ProductChoice> {
        use darxen_core::radar::ProductFamily;
        match self.name.as_str() {
            "p19r0" => Some(ProductChoice::new(ProductFamily::Reflectivity, catalog::Tilt::T0)),
            "p27v0" => Some(ProductChoice::new(ProductFamily::Velocity, catalog::Tilt::T0)),
            name => CatalogEntry::for_dir(name).map(|e| e.choice),
        }
    }

    /// Whether this is a super-resolution product (`00n0b`, `00n1g`…): from
    /// the AWS bucket, not tgftp.
    pub fn is_high_res(&self) -> bool {
        self.choice().is_some_and(|c| c.high_res)
    }

    /// The network this directory's product comes from.
    pub fn network(&self) -> Network {
        directory_network(&self.name)
    }

    /// The closest product to this one that site `icao` on `network`
    /// publishes (see [`catalog::closest_choice`]): itself on its own network
    /// (unless it is a below-0.5° tilt the site lacks), the same family at the
    /// nearest tilt on the other, else that network's default.
    pub fn for_site(&self, network: Network, icao: &str) -> ProductSpec {
        let choice = self.choice();
        // A grid directory both networks share (`p37cr`) is theirs alike.
        if let Some(c) = choice
            && CatalogEntry::for_choice(network, c).is_some_and(|e| e.dir == self.name)
            && catalog::offers(network, icao, c)
        {
            return self.clone();
        }
        if self.network() == network && choice.is_none_or(|c| catalog::offers(network, icao, c)) {
            return self.clone();
        }
        let choice = match choice {
            Some(choice) => catalog::closest_choice(self.network(), choice, network, icao),
            None => catalog::default_choice(network, icao),
        };
        Self::for_choice(network, choice).unwrap_or_else(|| Self::default_for(network))
    }

    /// Default reflectivity on `network`: `p94r0`, or the TDWR long-range
    /// scan `186zl` (225 nmi, about a WSR-88D's reach).
    pub fn default_for(network: Network) -> Self {
        match network {
            Network::Wsr88d => Self::base_reflectivity(),
            Network::Tdwr => ProductSpec { name: "186zl".to_owned() },
        }
    }

    /// The Level III product code files in this directory carry, when known.
    pub fn product_code(&self) -> Option<i16> {
        CatalogEntry::for_dir(&self.name)
            .map(|e| e.code)
            .or_else(|| EXTRA_CODES.iter().find(|(name, _)| *name == self.name).map(|&(_, code)| code))
    }
}

impl Default for ProductSpec {
    fn default() -> Self {
        Self::base_reflectivity()
    }
}

impl fmt::Display for ProductSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DS.{}", self.name)
    }
}

/// One radar site's product: where it lives on the server and in the cache.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceId {
    /// Four-letter ICAO identifier, lower case: `ktbw`.
    site: String,
    product: ProductSpec,
}

impl SourceId {
    /// `site` is an ICAO identifier (`KTBW`, `ktbw`, `TJUA`) or a three-letter
    /// CONUS identifier (`TBW`, which becomes `ktbw`); `product` is anything
    /// [`ProductSpec::parse`] accepts.
    pub fn new(site: &str, product: &str) -> Result<Self, FetchError> {
        Ok(SourceId { site: normalize_site(site)?, product: ProductSpec::parse(product)? })
    }

    /// [`SourceId::new`] with an already parsed product.
    pub fn with_product(site: &str, product: ProductSpec) -> Result<Self, FetchError> {
        Ok(SourceId { site: normalize_site(site)?, product })
    }

    /// Parses `live://KTBW/P94R0` or `live://KTBW` (base reflectivity).
    pub fn parse_live_uri(uri: &str) -> Result<Self, FetchError> {
        let rest = uri
            .get(..LIVE_URI_SCHEME.len())
            .filter(|scheme| scheme.eq_ignore_ascii_case(LIVE_URI_SCHEME))
            .map(|_| &uri[LIVE_URI_SCHEME.len()..])
            .ok_or_else(|| FetchError::InvalidUri(uri.to_owned()))?;
        let rest = rest.trim_end_matches('/');
        let (site, product) = match rest.split_once('/') {
            Some((site, product)) => (site, ProductSpec::parse(product)?),
            None => (rest, ProductSpec::default()),
        };
        Self::with_product(site, product).map_err(|e| match e {
            FetchError::InvalidSite(_) => FetchError::InvalidUri(uri.to_owned()),
            e => e,
        })
    }

    /// Canonical site key: `ktbw`.
    pub fn site(&self) -> &str {
        &self.site
    }

    /// The product directory.
    pub fn product(&self) -> &ProductSpec {
        &self.product
    }

    /// The site directory: `SI.ktbw`.
    pub fn site_dir(&self) -> String {
        format!("SI.{}", self.site)
    }

    /// Absolute server directory, with a trailing slash:
    /// `/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/`.
    pub fn remote_dir(&self) -> String {
        format!("{RADAR_ROOT}/{}/{}/", self.product.dir(), self.site_dir())
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.site.to_ascii_uppercase(), self.product)
    }
}

fn normalize_site(site: &str) -> Result<String, FetchError> {
    let trimmed = site.trim();
    let trimmed = match trimmed.get(..3) {
        Some(prefix) if prefix.eq_ignore_ascii_case("SI.") => &trimmed[3..],
        _ => trimmed,
    };
    if !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(FetchError::InvalidSite(site.to_owned()));
    }
    match trimmed.len() {
        3 => Ok(format!("k{}", trimmed.to_ascii_lowercase())),
        4 => Ok(trimmed.to_ascii_lowercase()),
        _ => Err(FetchError::InvalidSite(site.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_normalise_to_lower_case_icao() {
        for site in ["KTBW", "ktbw", "tbw", "TBW", " SI.ktbw "] {
            let id = SourceId::new(site, "N0Q").unwrap();
            assert_eq!((id.site(), id.site_dir().as_str()), ("ktbw", "SI.ktbw"), "{site}");
        }
        assert_eq!(SourceId::new("TJUA", "N0Q").unwrap().site(), "tjua");
        for bad in ["", "kt", "ktbwx", "../x", "k tb", "kt/w"] {
            assert!(matches!(SourceId::new(bad, "N0Q"), Err(FetchError::InvalidSite(_))), "{bad:?}");
        }
    }

    #[test]
    fn products_accept_directories_names_and_aliases() {
        let cases = [
            ("DS.p94r0", "DS.p94r0"),
            ("ds.P94R0", "DS.p94r0"),
            ("p94r0", "DS.p94r0"),
            ("P94R0", "DS.p94r0"),
            ("N0Q", "DS.p94r0"),
            ("n0q", "DS.p94r0"),
            ("P99V0", "DS.p99v0"),
            ("N0U", "DS.p99v0"),
            ("N0R", "DS.p19r0"),
            ("N0V", "DS.p27v0"),
            ("TR0", "DS.180z0"),
            ("TV0", "DS.182v0"),
            ("DS.00n0b", "DS.00n0b"),
            ("N0B", "DS.00n0b"),
            ("N0G", "DS.00n0g"),
            ("N0S", "DS.56rm0"),
            ("N3S", "DS.56rm3"),
            ("NSW", "DS.p30sw"),
            ("N0X", "DS.159x0"),
            ("NAC", "DS.161ca"),
            ("N1K", "DS.163k1"),
            ("NBH", "DS.165hb"),
            ("N2U", "DS.p99v2"),
            ("NAQ", "DS.p94ra"),
            ("TR2", "DS.180z2"),
            ("TV1", "DS.182v1"),
            ("DS.186zl", "DS.186zl"),
            ("TZL", "DS.186zl"),
        ];
        for (input, dir) in cases {
            assert_eq!(ProductSpec::parse(input).unwrap().dir(), dir, "{input}");
        }
        for bad in ["", "N0", "DS.", "DS.p94r", "DS.p94r0/..", "p9 r0", "DS.p94r00"] {
            assert!(ProductSpec::parse(bad).is_err(), "{bad:?}");
        }
        assert_eq!(ProductSpec::parse("N0Q").unwrap().product_code(), Some(94));
        assert_eq!(ProductSpec::parse("TV0").unwrap().product_code(), Some(182));
        assert_eq!(ProductSpec::parse("DS.zzzzz").unwrap().product_code(), None);
    }

    #[test]
    fn storm_overlays_have_aliases_and_codes() {
        for (alias, dir, code) in [("NST", "58sti", 58), ("NHI", "p59hi", 59), ("NMD", "141md", 141), ("NTV", "61tvs", 61)] {
            let spec = ProductSpec::parse(alias).unwrap();
            assert_eq!(spec.name(), dir);
            assert_eq!(spec.alias(), Some(alias));
            assert_eq!(spec.product_code(), Some(code));
            assert!(spec.is_storm());
            // Overlays, not choices.
            assert_eq!(spec.choice(), None);
        }
        assert!(!ProductSpec::base_reflectivity().is_storm());
    }

    #[test]
    fn products_map_across_networks() {
        let map = |p: &str, n| {
            let site = if n == Network::Tdwr { "TTPA" } else { "KTBW" };
            ProductSpec::parse(p).unwrap().for_site(n, site).name().to_owned()
        };
        for (wsr, tdwr) in [("p94r0", "186zl"), ("p99v0", "182v0")] {
            assert_eq!(map(wsr, Network::Tdwr), tdwr);
            assert_eq!(map(tdwr, Network::Wsr88d), wsr, "round trip");
            assert_eq!(map(wsr, Network::Wsr88d), wsr, "same network: unchanged");
        }
        for (wsr, tdwr) in [
            ("00n0b", "186zl"),
            ("p19r0", "186zl"),
            ("00n0g", "182v0"),
            ("p27v0", "182v0"),
            ("p94r1", "180z1"),
            ("p99v3", "182v2"),
            ("56rm0", "182v0"),
            ("p30sw", "182v0"),
            ("161c0", "186zl"),
        ] {
            assert_eq!(map(wsr, Network::Tdwr), tdwr, "{wsr}");
        }
        assert_eq!(map("180z0", Network::Wsr88d), "p94r0", "the short-range scan maps back too");
        assert_eq!(map("180z2", Network::Wsr88d), "p94r2");
        assert_eq!(map("32dhr", Network::Tdwr), "186zl", "unmapped: default reflectivity");
        assert_eq!(map("187z0", Network::Wsr88d), "p94r0");
        assert_eq!(ProductSpec::parse("TR0").unwrap().network(), Network::Tdwr);
        assert_eq!(ProductSpec::parse("p94r0").unwrap().alias(), Some("N0Q"));
        assert_eq!(ProductSpec::parse("180z0").unwrap().alias(), Some("TR0"));
        assert_eq!(ProductSpec::parse("186zl").unwrap().alias(), Some("TZL"));
        assert_eq!(ProductSpec::parse("TZL").unwrap().product_code(), Some(186));

        // Below 0.5°: only at the sites that publish it.
        assert_eq!(ProductSpec::parse("NXQ").unwrap().name(), "p94rx");
        assert_eq!(ProductSpec::parse("nzu").unwrap().name(), "p99vz");
        assert_eq!(ProductSpec::parse("p94rx").unwrap().alias(), Some("NXQ"));
        let at = |p: &str, site| ProductSpec::parse(p).unwrap().for_site(Network::Wsr88d, site).name().to_owned();
        assert_eq!(at("NXQ", "KTBW"), "p94r0");
        assert_eq!(at("NYU", "KTBW"), "p99v0");
        assert_eq!(at("NXQ", "KMAX"), "p94rx");
        assert_eq!(at("N0Q", "KMAX"), "p94r0", "0.5° stays 0.5°");
        assert_eq!(ProductSpec::parse("32dhr").unwrap().alias(), Some("DHR"));
        assert_eq!(ProductSpec::parse("N0Q").unwrap().network(), Network::Wsr88d);
        // A grid both networks publish stays put at a TDWR.
        let tdwr = |p: &str| ProductSpec::parse(p).unwrap().for_site(Network::Tdwr, "TTPA").name().to_owned();
        assert_eq!(tdwr("NCR"), "p37cr");
        assert_eq!(tdwr("NET"), "p41et");
        assert_eq!(tdwr("EET"), "p41et", "no digital echo tops at TDWRs");
        assert_eq!(tdwr("DVL"), "57vil");
        let wsr = |p: &str| ProductSpec::parse(p).unwrap().for_site(Network::Wsr88d, "KTBW").name().to_owned();
        assert_eq!((wsr("EET"), wsr("DVL")), ("135et".to_owned(), "134il".to_owned()));
        // The legacy grids still parse (CLI, saved products), and stay put.
        assert_eq!((wsr("NET"), wsr("NVL")), ("p41et".to_owned(), "57vil".to_owned()));
        assert_eq!(ProductSpec::parse("NET").unwrap().product_code(), Some(41));
        assert_eq!(tdwr("NCZ"), "p37cr", "CR 248 → CR 124");
        assert_eq!(tdwr("NML"), "186zl", "no layers at TDWRs");
    }

    #[test]
    fn every_catalogue_directory_parses_and_has_its_code() {
        for e in catalog::CATALOG.iter() {
            let by_dir = ProductSpec::parse(&format!("DS.{}", e.dir)).unwrap();
            let by_alias = ProductSpec::parse(e.alias).unwrap();
            assert_eq!(by_dir, by_alias, "{}", e.alias);
            assert_eq!(by_dir.product_code(), Some(e.code), "{}", e.dir);
            assert_eq!(by_dir.choice(), Some(e.choice), "{}", e.dir);
            // A shared grid directory counts as WSR-88D, its first network.
            if !e.choice.family.is_whole_volume() {
                assert_eq!(by_dir.network(), e.network, "{}", e.dir);
            }
            assert_eq!(ProductSpec::for_choice(e.network, e.choice), Some(by_dir));
            assert!(
                darxen_core::radar::product_info::product_info(e.code).is_some(),
                "{} decodes",
                e.dir
            );
        }
        assert_eq!(ProductSpec::parse("DS.00n0b").unwrap().product_code(), Some(153));
        assert_eq!(ProductSpec::parse("DS.00nag").unwrap().product_code(), Some(154));
        assert_eq!(ProductSpec::parse("DS.153r0").unwrap().product_code(), None, "not a server directory");
    }

    #[test]
    fn remote_directory_layout() {
        let id = SourceId::new("KTBW", "N0Q").unwrap();
        assert_eq!(id.remote_dir(), "/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/");
        assert_eq!(id.to_string(), "KTBW/DS.p94r0");
    }

    #[test]
    fn live_uris() {
        let id = SourceId::parse_live_uri("live://KTBW/P94R0").unwrap();
        assert_eq!((id.site(), id.product().dir().as_str()), ("ktbw", "DS.p94r0"));
        let id = SourceId::parse_live_uri("live://ktlx").unwrap();
        assert_eq!((id.site(), id.product().dir().as_str()), ("ktlx", "DS.p94r0"));
        let id = SourceId::parse_live_uri("LIVE://tbw/N0U/").unwrap();
        assert_eq!((id.site(), id.product().dir().as_str()), ("ktbw", "DS.p99v0"));
        for bad in ["live://", "live:///N0Q", "file:///x", "live://KTBW/NOPE!", "live://KT/N0Q"] {
            assert!(SourceId::parse_live_uri(bad).is_err(), "{bad:?}");
        }
    }
}
