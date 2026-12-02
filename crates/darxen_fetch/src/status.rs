//! A radar's own status: the newest outage notice (free text message,
//! `DS.75ftm`) and operating state (general status message, `DS.p2gsm`)
//! of a site, and which sites sent a notice when (the outage index).
//!
//! Both rings are read through a [`RadarRemote`], so HTTPS with the FTP
//! fallback applies. They are not kept in the frame cache, which holds
//! radar products: the parsed message is kept in memory instead, by slot
//! and time, and downloaded again only when the listing shows a newer one.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use darxen_core::status::{parse_ftm, parse_gsm, FreeText, GeneralStatus};

use crate::{
    listing::{RingEntry, SiteDir},
    remote::RadarRemote,
    FetchError, ProductSpec, SourceId,
};

/// Reads status messages for any site through one remote.
pub struct SiteStatusSource<R> {
    remote: R,
    ftm: HashMap<String, (RingEntry, FreeText)>,
    gsm: HashMap<String, (RingEntry, GeneralStatus)>,
}

impl<R: RadarRemote> SiteStatusSource<R> {
    pub fn new(remote: R) -> Self {
        SiteStatusSource { remote, ftm: HashMap::new(), gsm: HashMap::new() }
    }

    /// Every site's free text directory and when it last changed (its
    /// newest message): one listing for the whole network.
    pub fn outage_index(&mut self, now: DateTime<Utc>) -> Result<Vec<SiteDir>, FetchError> {
        self.remote.list_sites(&ProductSpec::free_text(), now)
    }

    /// `site`'s newest free text message, by modification time (most rings
    /// have no `sn.last`); `None` when it has none.
    pub fn latest_ftm(&mut self, site: &str, now: DateTime<Utc>) -> Result<Option<FreeText>, FetchError> {
        let source = SourceId::with_product(site, ProductSpec::free_text())?;
        let listing = self.remote.list(&source, now)?;
        let Some(&entry) = listing.newest_by_mtime() else { return Ok(None) };
        if let Some((seen, ftm)) = self.ftm.get(source.site())
            && *seen == entry
        {
            return Ok(Some(ftm.clone()));
        }
        let bytes = self.remote.retrieve(&source, entry.seq)?;
        let ftm = parse_ftm(source.site(), &bytes, entry.mtime).map_err(|e| invalid(&source, &entry, e))?;
        self.ftm.insert(source.site().to_owned(), (entry, ftm.clone()));
        Ok(Some(ftm))
    }

    /// `site`'s newest general status message (`sn.last`); `None` when it
    /// has none.
    pub fn latest_gsm(&mut self, site: &str, now: DateTime<Utc>) -> Result<Option<GeneralStatus>, FetchError> {
        let source = SourceId::with_product(site, ProductSpec::general_status())?;
        let listing = self.remote.list(&source, now)?;
        let Some(&entry) = listing.newest() else { return Ok(None) };
        if let Some((seen, gsm)) = self.gsm.get(source.site())
            && *seen == entry
        {
            return Ok(Some(gsm.clone()));
        }
        let bytes = self.remote.retrieve(&source, entry.seq)?;
        let gsm = parse_gsm(&bytes).map_err(|e| invalid(&source, &entry, e))?;
        self.gsm.insert(source.site().to_owned(), (entry, gsm.clone()));
        Ok(Some(gsm))
    }
}

fn invalid(source: &SourceId, entry: &RingEntry, reason: impl ToString) -> FetchError {
    FetchError::InvalidFrame { source_id: source.to_string(), file: entry.file_name(), reason: reason.to_string() }
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;
    use crate::remote::FakeRemote;

    const KTBW_FTM: &[u8] = include_bytes!("../../darxen_core/tests/fixtures/status/DS.75ftm.ktbw");
    const KTBW_GSM: &[u8] = include_bytes!("../../darxen_core/tests/fixtures/status/DS.p2gsm.ktbw");

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn the_newest_notice_is_picked_by_time_without_sn_last() {
        let remote = FakeRemote::new();
        let source = SourceId::with_product("KTBW", ProductSpec::free_text()).unwrap();
        let old = at("2026-10-23T15:22:00Z");
        // The ring was last written at slot 44; a stale slot after it has a
        // later number but an older time.
        remote.set_next_seq(&source, 44);
        remote.push(&source, KTBW_FTM.to_vec(), at("2026-11-05T12:05:00Z"));
        remote.push(&source, b"NOUS62 KTBW 231522\r\r\nFTMTBW\r\r\nOLDER NOTICE\r\r\n".to_vec(), old);
        remote.push(&source, b"NOUS62 KTBW 231522\r\r\nFTMTBW\r\r\nOLDEST\r\r\n".to_vec(), old - Duration::days(30));
        remote.clear_last(&source);

        let mut status = SiteStatusSource::new(remote.clone());
        let now = at("2026-12-01T00:00:00Z");
        let ftm = status.latest_ftm("ktbw", now).unwrap().unwrap();
        assert_eq!(ftm.text, "KTBW WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z.");
        assert_eq!(remote.retr_count(), 1);
        // Unchanged: listed again, not downloaded again.
        status.latest_ftm("KTBW", now).unwrap();
        assert_eq!((remote.list_count(), remote.retr_count()), (2, 1));

        // A new notice, in the slot after the newest.
        remote.set_next_seq(&source, 45);
        remote.push(&source, b"NOUS62 KTBW 011600\r\r\nFTMTBW\r\r\nKTBW IS BACK IN SERVICE.\r\r\n".to_vec(), now);
        remote.clear_last(&source);
        let ftm = status.latest_ftm("KTBW", now).unwrap().unwrap();
        assert_eq!((ftm.text.as_str(), ftm.issued, ftm.dated), ("KTBW IS BACK IN SERVICE.", now, false));
        assert_eq!(status.latest_ftm("KDGX", now).unwrap(), None, "no ring");
    }

    #[test]
    fn the_status_comes_from_sn_last_and_bad_files_are_errors() {
        let remote = FakeRemote::new();
        let source = SourceId::with_product("KTBW", ProductSpec::general_status()).unwrap();
        remote.push(&source, KTBW_GSM.to_vec(), at("2026-11-30T23:00:00Z"));
        let mut status = SiteStatusSource::new(remote.clone());
        let now = at("2026-11-30T23:30:00Z");
        assert_eq!(status.latest_gsm("KTBW", now).unwrap().unwrap().vcp, 215);
        remote.push(&source, b"not a status message at all".to_vec(), now);
        assert!(matches!(status.latest_gsm("KTBW", now), Err(FetchError::InvalidFrame { .. })));
        remote.set_offline(true);
        assert!(matches!(status.latest_gsm("KTBW", now), Err(FetchError::Remote { .. })));
    }

    #[test]
    fn the_outage_index_is_one_listing() {
        let remote = FakeRemote::new();
        let sites = vec![
            SiteDir { site: "KDGX".into(), mtime: at("2026-11-30T23:05:00Z") },
            SiteDir { site: "TJFK".into(), mtime: at("2026-11-30T18:55:00Z") },
        ];
        remote.set_sites(&ProductSpec::free_text(), sites.clone());
        let mut status = SiteStatusSource::new(remote.clone());
        assert_eq!(status.outage_index(at("2026-12-01T00:00:00Z")).unwrap(), sites);
        assert_eq!(remote.list_count(), 1);
    }
}
