//! The public AWS bucket `unidata-nexrad-level2`: each WSR-88D's Level II
//! volumes, for the 3D view's reflectivity volume. Level II isn't in the
//! product catalogue: the 3D view asks for a site's newest volume alone.
//!
//! Keys are `<YYYY>/<MM>/<DD>/<SITE>/<SITE><YYYYMMDD>_<HHMMSS>_V06`, the
//! volume's start, written when the volume ends (about 4 to 10 minutes per
//! volume, 6 to 20 MB). A `_MDM` key beside some is model data, not a volume.
//!
//! Pure parsing and URL building, like [`crate::s3`], so it builds for
//! `wasm32`, where the browser makes the requests; elsewhere [`get`] does.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};

use crate::s3::{ListQuery, NotAListing, S3Page};

/// The bucket's HTTPS endpoint. It sends `Access-Control-Allow-Origin: *`,
/// so browsers can read it directly.
pub const LEVEL2_BASE: &str = "https://unidata-nexrad-level2.s3.amazonaws.com";

/// One volume in the bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level2Key {
    /// The object key.
    pub key: String,
    /// The ICAO (`KTBW`).
    pub site: String,
    /// The volume's start, to the second.
    pub time: DateTime<Utc>,
    pub size_bytes: u64,
}

impl Level2Key {
    /// `2022/09/28/KTBW/KTBW20220928_190142_V06`; `None` for anything else,
    /// a `_MDM` key included.
    pub fn parse(key: &str, size_bytes: u64) -> Option<Level2Key> {
        let name = key.rsplit('/').next()?;
        let (stem, version) = name.rsplit_once('_')?;
        if !(version.starts_with('V') && version.len() == 3 && version[1..].bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let (site_date, hms) = stem.split_once('_')?;
        if site_date.len() != 12 || hms.len() != 6 {
            return None;
        }
        let (site, ymd) = site_date.split_at(4);
        let num = |t: &str| t.parse::<u32>().ok();
        let date = NaiveDate::from_ymd_opt(ymd[..4].parse().ok()?, num(&ymd[4..6])?, num(&ymd[6..])?)?;
        let time = date.and_hms_opt(num(&hms[..2])?, num(&hms[2..4])?, num(&hms[4..])?)?;
        Some(Level2Key { key: key.to_owned(), site: site.to_ascii_uppercase(), time: Utc.from_utc_datetime(&time), size_bytes })
    }
}

/// The prefix of `icao`'s volumes on the UTC day holding `t`:
/// `2022/09/28/KTBW/`.
pub fn day_prefix(icao: &str, t: DateTime<Utc>) -> String {
    format!("{}/{}/", t.format("%Y/%m/%d"), icao.to_ascii_uppercase())
}

/// The listings that find `icao`'s newest volume at `now`: its volumes
/// today after `after` (the newest key already known, which skips the
/// rest of the day), then yesterday's for a day not yet holding one.
pub fn newest_list_urls(base: &str, icao: &str, now: DateTime<Utc>, after: Option<&str>) -> Vec<String> {
    let today = day_prefix(icao, now);
    let yesterday = day_prefix(icao, now - Duration::days(1));
    let after_today = after.filter(|a| a.starts_with(&today));
    vec![
        ListQuery { prefix: &today, start_after: after_today, ..Default::default() }.url(base, None),
        ListQuery { prefix: &yesterday, ..Default::default() }.url(base, None),
    ]
}

/// The newest of `icao`'s volumes in a listing that started by `now`, or
/// `None` when it has none. Live, that is the newest; a replay's day holds
/// volumes after its clock.
pub fn newest(xml: &str, icao: &str, now: DateTime<Utc>) -> Result<Option<Level2Key>, NotAListing> {
    let page = S3Page::parse(xml)?;
    Ok(page
        .keys
        .iter()
        .filter_map(|o| Level2Key::parse(&o.key, o.size_bytes))
        .filter(|k| k.site.eq_ignore_ascii_case(icao) && k.time <= now)
        .max_by(|a, b| a.time.cmp(&b.time)))
}

/// The body of a GET of `url`, a listing or a volume: as long as it takes
/// while bytes keep coming (a volume is 4 to 20 MB), up to half an hour.
#[cfg(not(target_arch = "wasm32"))]
pub fn get(url: &str) -> Result<Vec<u8>, crate::FetchError> {
    use std::{sync::OnceLock, time::Duration};

    use crate::remote::{aws_agent, aws_fetch, Got};

    /// Several times the largest volume.
    const MAX_BYTES: u64 = 128 << 20;
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();

    let agent = AGENT.get_or_init(|| aws_agent(Duration::from_secs(30 * 60)));
    let failed = |message: String| crate::FetchError::Remote { op: "GET", message: format!("{url}: {message}") };
    match aws_fetch(agent, url, MAX_BYTES).map_err(failed)? {
        Got::Body(body) => Ok(body),
        Got::Status(status) => Err(failed(format!("HTTP {status}"))),
    }
}

/// The URL of `key`'s object.
pub fn object_url(base: &str, key: &str) -> String {
    format!("{}/{key}", base.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = include_str!("../tests/data/level2/ktbw_2022_09_28_19.xml");

    #[test]
    fn keys_parse() {
        let k = Level2Key::parse("2022/09/28/KTBW/KTBW20220928_190142_V06", 18_626_346).unwrap();
        assert_eq!(k.site, "KTBW");
        assert_eq!(k.time, Utc.with_ymd_and_hms(2022, 9, 28, 19, 1, 42).unwrap());
        assert_eq!(k.size_bytes, 18_626_346);
        assert_eq!(Level2Key::parse("2022/09/28/KTBW/KTBW20220928_195456_V06_MDM", 1), None);
        assert_eq!(Level2Key::parse("2022/09/28/KTBW/NWS_NEXRAD_junk", 1), None);
        assert_eq!(Level2Key::parse("2022/09/28/KTBW/KTBW20220928_1901_V06", 1), None);
    }

    #[test]
    fn the_newest_volume_of_a_listing() {
        let live = Utc.with_ymd_and_hms(2022, 9, 28, 20, 30, 0).unwrap();
        let k = newest(DAY, "KTBW", live).unwrap().unwrap();
        assert_eq!(k.key, "2022/09/28/KTBW/KTBW20220928_195456_V06", "not the _MDM after it");
        // A replay at 19:10: the volume that started at 19:08:22.
        let replay = Utc.with_ymd_and_hms(2022, 9, 28, 19, 10, 0).unwrap();
        assert_eq!(newest(DAY, "KTBW", replay).unwrap().unwrap().key, "2022/09/28/KTBW/KTBW20220928_190822_V06");
        assert_eq!(newest(DAY, "KMLB", live).unwrap(), None);
        assert_eq!(newest("<ListBucketResult></ListBucketResult>", "KTBW", live).unwrap(), None);
        assert!(newest("<Error><Code>AccessDenied</Code></Error>", "KTBW", live).is_err());
    }

    #[test]
    fn listing_urls() {
        let now = Utc.with_ymd_and_hms(2022, 9, 28, 19, 58, 0).unwrap();
        let urls = newest_list_urls(LEVEL2_BASE, "ktbw", now, Some("2022/09/28/KTBW/KTBW20220928_195456_V06"));
        assert_eq!(
            urls,
            [
                "https://unidata-nexrad-level2.s3.amazonaws.com/?list-type=2&prefix=2022%2F09%2F28%2FKTBW%2F\
                 &start-after=2022%2F09%2F28%2FKTBW%2FKTBW20220928_195456_V06",
                "https://unidata-nexrad-level2.s3.amazonaws.com/?list-type=2&prefix=2022%2F09%2F27%2FKTBW%2F",
            ]
        );
        // A key from yesterday doesn't narrow today's listing.
        let urls = newest_list_urls(LEVEL2_BASE, "KTBW", now, Some("2022/09/27/KTBW/KTBW20220927_235800_V06"));
        assert!(!urls[0].contains("start-after"));
        assert_eq!(
            object_url(LEVEL2_BASE, "2022/09/28/KTBW/KTBW20220928_190142_V06"),
            "https://unidata-nexrad-level2.s3.amazonaws.com/2022/09/28/KTBW/KTBW20220928_190142_V06"
        );
    }
}
