//! Radar site and product addressing on `tgftp.nws.noaa.gov`.

use std::fmt;

use crate::FetchError;

/// Prefix for live-data URIs: `live://<site>[/<product>]`.
pub const LIVE_URI_SCHEME: &str = "live://";

/// Root of the Level III tree on the NWS Telecommunications Gateway.
pub const RADAR_ROOT: &str = "/SL.us008001/DF.of/DC.radar";

/// Short names accepted for common products, and their RPG directories.
const ALIASES: [(&str, &str); 10] = [
    ("N0Q", "p94r0"),   // digital base reflectivity, 0.5°
    ("P94R0", "p94r0"),
    ("N0U", "p99v0"),   // digital base velocity, 0.5°
    ("P99V0", "p99v0"),
    ("N0R", "p19r0"),   // base reflectivity, 16 levels
    ("N0V", "p27v0"),   // base velocity, 16 levels
    ("TR0", "180z0"),   // TDWR digital base reflectivity
    ("TV0", "182v0"),   // TDWR digital base velocity
    ("DHR", "p32r0"),   // digital hybrid scan reflectivity
    ("N0S", "p56r0"),   // storm-relative velocity
];

/// Product codes of the RPG directories, for checking downloads.
const PRODUCT_CODES: [(&str, i16); 11] = [
    ("p19r0", 19),
    ("p27v0", 27),
    ("p32r0", 32),
    ("p56r0", 56),
    ("p94r0", 94),
    ("p99v0", 99),
    ("153r0", 153),
    ("154v0", 154),
    ("180z0", 180),
    ("182v0", 182),
    ("186z0", 186),
];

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
    /// (`p94r0`), or an alias (`N0Q`, `P94R0`, `N0U`, `N0R`, `N0V`, `TR0`, `TV0`, …).
    pub fn parse(product: &str) -> Result<Self, FetchError> {
        let trimmed = product.trim();
        if let Some((_, name)) = ALIASES.iter().find(|(alias, _)| alias.eq_ignore_ascii_case(trimmed)) {
            return Ok(ProductSpec { name: (*name).to_owned() });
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

    /// The directory name without `DS.`: `p94r0`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The Level III product code files in this directory carry, when known.
    pub fn product_code(&self) -> Option<i16> {
        PRODUCT_CODES.iter().find(|(name, _)| *name == self.name).map(|&(_, code)| code)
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
            ("DS.153r0", "DS.153r0"),
            ("DS.154v0", "DS.154v0"),
            ("DS.186z0", "DS.186z0"),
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
