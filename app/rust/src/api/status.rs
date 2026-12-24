//! A radar's own status for the app (`app/lib/src/site_status.dart`): its
//! newest outage notice (free text message) and operating state (general
//! status message), and which sites sent a notice when.
//!
//! Native apps fetch through [`fetch_site_status`] and
//! [`fetch_outage_index`] (HTTPS, falling back to FTP). The web app fetches
//! the same files through `/tgftp` itself and hands them to the `parse_*`
//! helpers, as the live watch does. The headline is built here, so every
//! platform says the same thing.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Mutex, OnceLock, PoisonError};

use darxen_core::status::{parse_ftm, parse_gsm, FreeText, GeneralStatus, Mode};
use darxen_fetch::{
    chrono::DateTime,
    listing::{RingListing, SiteDir},
    ProductSpec, SourceId,
};
use flutter_rust_bridge::frb;

use super::web_live::RingSlotDto;

/// A free text message: an outage notice, its explanation or its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeTextDto {
    /// `KTBW`.
    pub site: String,
    /// Line breaks kept.
    pub text: String,
    /// The text on one line, for the status line.
    pub one_line: String,
    /// From its `Message Date:` line, else when the server listed it.
    pub issued_epoch: i64,
}

/// The radar's operating state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralStatusDto {
    /// The RDA's: `operate`, `standby`, `startup`, `restart`, `indeterminate`.
    pub state: String,
    /// `online`, `inoperable`, `commanded shutdown`, `maintenance required`, …
    pub operability: String,
    /// `precip`, `clear air`, or `None`.
    pub mode: Option<String>,
    pub vcp: u16,
    /// `available`, `degraded`, `not available`, `unknown`.
    pub availability: String,
    /// For the tooltip: `Precip mode · VCP 215`.
    pub summary: String,
    pub issued_epoch: i64,
    /// `KTBW radar in standby (status 19:00Z)` when the radar is not
    /// operating; `None` when it is.
    pub headline: Option<String>,
}

/// What a site says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteStatusDto {
    /// `KTBW`.
    pub site: String,
    /// The newest notice, however old.
    pub ftm: Option<FreeTextDto>,
    pub gsm: Option<GeneralStatusDto>,
    /// The operating-state line for the status line: the GSM's headline.
    pub headline: Option<String>,
}

/// A site with notices, and when its newest was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutageDto {
    /// `KTBW`.
    pub site: String,
    pub mtime_epoch: i64,
}

/// Where a site's status files are, below the server's base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusDirs {
    /// `/SL.us008001/DF.of/DC.radar/DS.75ftm/SI.ktbw/`.
    pub ftm_dir: String,
    /// `/SL.us008001/DF.of/DC.radar/DS.p2gsm/SI.ktbw/`.
    pub gsm_dir: String,
}

fn ftm_dto(ftm: &FreeText) -> FreeTextDto {
    FreeTextDto {
        site: ftm.site.clone(),
        text: ftm.text.clone(),
        one_line: ftm.one_line(),
        issued_epoch: ftm.issued.timestamp(),
    }
}

fn gsm_dto(site: &str, gsm: &GeneralStatus) -> GeneralStatusDto {
    GeneralStatusDto {
        state: gsm.rda_state().name().to_owned(),
        operability: gsm.rda_operability.name().to_owned(),
        mode: match gsm.mode {
            Mode::Precipitation => Some("precip".to_owned()),
            Mode::ClearAir => Some("clear air".to_owned()),
            Mode::Unknown(_) => None,
        },
        vcp: gsm.vcp,
        availability: gsm.product_availability().name().to_owned(),
        summary: gsm.summary(),
        issued_epoch: gsm.issued.timestamp(),
        headline: gsm.headline(site),
    }
}

fn site_dto(site: &str, ftm: Option<FreeTextDto>, gsm: Option<GeneralStatusDto>) -> SiteStatusDto {
    SiteStatusDto {
        site: site.trim().to_ascii_uppercase(),
        headline: gsm.as_ref().and_then(|g| g.headline.clone()),
        ftm,
        gsm,
    }
}

fn outage_dtos(sites: Vec<SiteDir>) -> Vec<OutageDto> {
    sites.into_iter().map(|s| OutageDto { site: s.site, mtime_epoch: s.mtime.timestamp() }).collect()
}

// -- Native -------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
type Source = darxen_fetch::status::SiteStatusSource<darxen_fetch::remote::NwsRemote>;

#[cfg(not(target_arch = "wasm32"))]
fn source() -> std::sync::MutexGuard<'static, Source> {
    static SOURCE: OnceLock<Mutex<Source>> = OnceLock::new();
    SOURCE
        .get_or_init(|| Mutex::new(Source::new(darxen_fetch::remote::NwsRemote::shared())))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// `site`'s newest notice and status, fetched (native only). Fails only
/// when neither could be read.
pub fn fetch_site_status(site: String) -> Result<SiteStatusDto, String> {
    #[cfg(target_arch = "wasm32")]
    {
        Err(format!("{site}: on the web, the app fetches status files itself"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let now = darxen_fetch::replay::now();
        let mut source = source();
        let ftm = source.latest_ftm(&site, now);
        let gsm = source.latest_gsm(&site, now);
        let site = site.trim().to_ascii_uppercase();
        match (ftm, gsm) {
            (Err(e), Err(_)) => Err(e.to_string()),
            (ftm, gsm) => Ok(site_dto(
                &site,
                ftm.ok().flatten().as_ref().map(ftm_dto),
                gsm.ok().flatten().as_ref().map(|g| gsm_dto(&site, g)),
            )),
        }
    }
}

/// Every site with notices and when its newest was written: one listing
/// (native only).
pub fn fetch_outage_index() -> Result<Vec<OutageDto>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        Err("on the web, the app fetches the outage index itself".to_owned())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Not through `source()`: a slow index must not hold up a site's status.
        let mut index = Source::new(darxen_fetch::remote::NwsRemote::shared());
        let sites = index.outage_index(darxen_fetch::replay::now()).map_err(|e| e.to_string())?;
        Ok(outage_dtos(sites))
    }
}

// -- Web: the app fetches, these parse ----------------------------------------

/// The directory listing every site's notices (`DS.75ftm/`).
#[frb(sync)]
pub fn outage_index_dir() -> String {
    ProductSpec::free_text().remote_dir()
}

/// Where `site`'s notices and status messages are.
#[frb(sync)]
pub fn site_status_dirs(site: String) -> Result<StatusDirs, String> {
    let dir = |product| SourceId::with_product(&site, product).map(|s| s.remote_dir()).map_err(|e| e.to_string());
    Ok(StatusDirs { ftm_dir: dir(ProductSpec::free_text())?, gsm_dir: dir(ProductSpec::general_status())? })
}

/// The outage index from the `DS.75ftm/` index page.
#[frb(sync)]
pub fn parse_outage_index(html: String) -> Result<Vec<OutageDto>, String> {
    SiteDir::from_index_html(&html)
        .map(outage_dtos)
        .ok_or_else(|| "the server did not answer with a directory index".into())
}

/// The newest notice in a site's `DS.75ftm` index page, by modification
/// time; `None` for an empty ring.
#[frb(sync)]
pub fn newest_ftm_slot(html: String) -> Result<Option<RingSlotDto>, String> {
    let listing = RingListing::from_index_html(&html).ok_or("the server did not answer with a directory index")?;
    Ok(listing.newest_by_mtime().map(|e| RingSlotDto { seq: e.seq, mtime_epoch: e.mtime.timestamp() }))
}

/// A notice downloaded from `site`'s ring, listed at `listed_epoch`.
#[frb(sync)]
pub fn parse_ftm_dto(site: String, bytes: Vec<u8>, listed_epoch: i64) -> Result<FreeTextDto, String> {
    let listed = DateTime::from_timestamp(listed_epoch, 0).ok_or("listing time out of range")?;
    parse_ftm(&site, &bytes, listed).map(|f| ftm_dto(&f)).map_err(|e| e.to_string())
}

/// A status message downloaded from `site`'s ring.
#[frb(sync)]
pub fn parse_gsm_dto(site: String, bytes: Vec<u8>) -> Result<GeneralStatusDto, String> {
    parse_gsm(&bytes).map(|g| gsm_dto(&site.trim().to_ascii_uppercase(), &g)).map_err(|e| e.to_string())
}

/// The status of `site` from what the web app fetched.
#[frb(sync)]
pub fn combine_site_status(site: String, ftm: Option<FreeTextDto>, gsm: Option<GeneralStatusDto>) -> SiteStatusDto {
    site_dto(&site, ftm, gsm)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KTBW_FTM: &[u8] = include_bytes!("../../../../crates/darxen_core/tests/fixtures/status/DS.75ftm.ktbw");
    const KTBW_GSM: &[u8] = include_bytes!("../../../../crates/darxen_core/tests/fixtures/status/DS.p2gsm.ktbw");

    #[test]
    fn the_web_helpers_parse_what_the_app_fetched() {
        let ftm = parse_ftm_dto("ktbw".into(), KTBW_FTM.to_vec(), 1_793_880_300).unwrap();
        assert_eq!(ftm.site, "KTBW");
        assert_eq!(ftm.issued_epoch, 1_793_880_316, "2026-11-05T12:05:16Z, from the message");
        let mut standby = KTBW_GSM.to_vec();
        standby[30 + 70..30 + 72].copy_from_slice(&0x0004u16.to_be_bytes()); // HW36: standby
        let gsm = parse_gsm_dto("ktbw".into(), standby).unwrap();
        assert_eq!((gsm.state.as_str(), gsm.mode.as_deref(), gsm.vcp), ("standby", Some("precip"), 215));
        let status = combine_site_status("ktbw".into(), Some(ftm), Some(gsm));
        assert_eq!(status.headline.as_deref(), Some("KTBW radar in standby (status 23:00Z)"));
        let operating = parse_gsm_dto("KTBW".into(), KTBW_GSM.to_vec()).unwrap();
        assert_eq!((operating.headline, operating.summary.as_str()), (None, "Precip mode · VCP 215"));
        assert!(parse_gsm_dto("KTBW".into(), KTBW_FTM.to_vec()).is_err());

        let dirs = site_status_dirs("TBW".into()).unwrap();
        assert_eq!(dirs.ftm_dir, "/SL.us008001/DF.of/DC.radar/DS.75ftm/SI.ktbw/");
        assert_eq!(dirs.gsm_dir, "/SL.us008001/DF.of/DC.radar/DS.p2gsm/SI.ktbw/");
        assert_eq!(outage_index_dir(), "/SL.us008001/DF.of/DC.radar/DS.75ftm/");
        assert!(parse_outage_index("<title>Sign in</title>".into()).is_err());
    }
}
