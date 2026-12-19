//! The public AWS bucket `unidata-nexrad-level3`: its S3 `ListObjectsV2`
//! listings and its key names, shared by the archive fetcher
//! ([`crate::archive::AwsLevel3`]), the live super-resolution remote
//! ([`crate::remote::AwsLevel3Remote`]) and, on the web, the browser's
//! watch (through the bridge).
//!
//! Keys are `<SITE3>_<PRODUCT>_<YYYY>_<MM>_<DD>_<HH>_<MI>_<SS>`, the time
//! the product was sent: `TBW_N0B_2026_12_18_21_23_19`. `SITE3` is the ICAO
//! id without its first letter ([`site3`]): TBW, JUA, GUA, HKI.
//!
//! Pure parsing and URL building only, so it builds for `wasm32`; the
//! requests are the caller's.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Timelike, Utc};

use crate::listing::{FileName, ListEntry, RingEntry, RingListing, RING_SIZE};

/// The bucket's HTTPS endpoint. It sends `Access-Control-Allow-Origin: *`,
/// so browsers can read it directly.
pub const AWS_BASE: &str = "https://unidata-nexrad-level3.s3.amazonaws.com";

/// One page of an S3 `ListObjectsV2` response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct S3Page {
    /// The listed objects.
    pub keys: Vec<S3Object>,
    /// `CommonPrefixes` (with a delimiter).
    pub prefixes: Vec<String>,
    /// The continuation token for the next page, when truncated.
    pub next: Option<String>,
}

/// One object of an S3 listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct S3Object {
    pub key: String,
    pub size_bytes: u64,
    /// When the object was written; `None` if the listing left it out.
    pub last_modified: Option<DateTime<Utc>>,
}

/// A response that is not an S3 listing (an error page, say).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not an S3 listing: {0}")]
pub struct NotAListing(pub String);

/// The text of each `<tag>…</tag>` in `xml`, entities decoded.
fn tag_texts<'a>(xml: &'a str, tag: &str) -> impl Iterator<Item = String> + 'a {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut rest = xml;
    std::iter::from_fn(move || {
        let start = rest.find(&open)? + open.len();
        let end = rest[start..].find(&close)? + start;
        let text = &rest[start..end];
        rest = &rest[end + close.len()..];
        Some(decode_entities(text))
    })
}

fn decode_entities(text: &str) -> String {
    text.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

impl S3Page {
    pub fn parse(xml: &str) -> Result<S3Page, NotAListing> {
        if !xml.contains("<ListBucketResult") {
            return Err(NotAListing(xml.chars().take(120).collect()));
        }
        let keys = tag_texts(xml, "Contents")
            .filter_map(|c| {
                let key = tag_texts(&c, "Key").next()?;
                let size_bytes = tag_texts(&c, "Size").next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let last_modified = tag_texts(&c, "LastModified")
                    .next()
                    .and_then(|t| DateTime::parse_from_rfc3339(&t).ok())
                    .map(|t| t.with_timezone(&Utc));
                Some(S3Object { key, size_bytes, last_modified })
            })
            .collect();
        let prefixes = tag_texts(xml, "CommonPrefixes").filter_map(|c| tag_texts(&c, "Prefix").next()).collect();
        let truncated = tag_texts(xml, "IsTruncated").next().is_some_and(|t| t == "true");
        let next = if truncated { tag_texts(xml, "NextContinuationToken").next() } else { None };
        Ok(S3Page { keys, prefixes, next })
    }
}

/// `text` percent-encoded for a query value.
pub fn query_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What to list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListQuery<'a> {
    pub prefix: &'a str,
    /// Groups keys into `CommonPrefixes` up to this.
    pub delimiter: Option<&'a str>,
    /// Only keys after this one (in key order): a poll's new keys.
    pub start_after: Option<&'a str>,
}

impl ListQuery<'_> {
    /// The listing URL at `base`, for the page after `token` (the first
    /// page without).
    pub fn url(&self, base: &str, token: Option<&str>) -> String {
        let mut url = format!("{}/?list-type=2&prefix={}", base.trim_end_matches('/'), query_encode(self.prefix));
        if let Some(d) = self.delimiter {
            url.push_str(&format!("&delimiter={}", query_encode(d)));
        }
        if let Some(s) = self.start_after {
            url.push_str(&format!("&start-after={}", query_encode(s)));
        }
        if let Some(t) = token {
            url.push_str(&format!("&continuation-token={}", query_encode(t)));
        }
        url
    }

    /// Every page, through `get` (a URL to its body), following
    /// continuation tokens; at most `max_pages`.
    pub fn list_all<E: From<NotAListing>>(
        &self,
        base: &str,
        max_pages: usize,
        mut get: impl FnMut(&str) -> Result<String, E>,
    ) -> Result<S3Page, E> {
        let mut all = S3Page::default();
        let mut token: Option<String> = None;
        for _ in 0..max_pages.max(1) {
            let page = S3Page::parse(&get(&self.url(base, token.as_deref()))?)?;
            all.keys.extend(page.keys);
            all.prefixes.extend(page.prefixes);
            match page.next {
                Some(next) => token = Some(next),
                None => break,
            }
        }
        Ok(all)
    }
}

/// A key's site: the ICAO id without its first letter, upper case
/// (`KTBW` → `TBW`, `TJUA` → `JUA`, `PGUA` → `GUA`).
pub fn site3(icao: &str) -> String {
    icao.get(1..).unwrap_or_default().to_ascii_uppercase()
}

/// What a key says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsKey {
    /// `TBW`.
    pub site3: String,
    /// `N0B`.
    pub product: String,
    /// When the product was sent, to the second.
    pub time: DateTime<Utc>,
}

impl AwsKey {
    /// `TBW_N0B_2026_12_18_21_23_19`; `None` for anything else.
    pub fn parse(key: &str) -> Option<AwsKey> {
        let parts: Vec<&str> = key.split('_').collect();
        let [site3, product, y, mo, d, h, mi, s] = parts[..] else { return None };
        if product.len() != 3 {
            return None;
        }
        let num = |t: &str| t.parse::<u32>().ok();
        let date = NaiveDate::from_ymd_opt(y.parse().ok()?, num(mo)?, num(d)?)?;
        let time = Utc.from_utc_datetime(&date.and_hms_opt(num(h)?, num(mi)?, num(s)?)?);
        Some(AwsKey { site3: site3.to_owned(), product: product.to_owned(), time })
    }

    /// Whether this key is site `icao`'s.
    pub fn is_site(&self, icao: &str) -> bool {
        self.site3.eq_ignore_ascii_case(&site3(icao))
    }
}

/// The key prefix of `product` at site `icao` in the hour holding `t`:
/// `TBW_N0B_2026_12_18_21`.
pub fn hour_prefix(icao: &str, product: &str, t: DateTime<Utc>) -> String {
    let hour = t.with_minute(0).and_then(|t| t.with_second(0)).unwrap_or(t);
    format!("{}_{}_{}", site3(icao), product.to_ascii_uppercase(), hour.format("%Y_%m_%d_%H"))
}

// -- Keys as a ring ----------------------------------------------------------

/// A key's ring slot is its time in steps of this many seconds: scans are
/// further apart, and [`RING_SIZE`] steps (2 h 5 min) hold [`KEEP`].
pub const RING_STEP_SECS: i64 = 30;

/// How far back a source's keys are kept and listed.
pub const KEEP: Duration = Duration::hours(2);

/// The ring slot of a key sent at `t`: the same on every poll and after a
/// restart, so cached frames keep their slot.
pub fn ring_seq(t: DateTime<Utc>) -> u16 {
    (t.timestamp().div_euclid(RING_STEP_SECS) % i64::from(RING_SIZE)) as u16
}

/// One listing request: a key prefix, and the key it starts after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HourQuery {
    pub prefix: String,
    pub start_after: Option<String>,
}

impl HourQuery {
    pub fn query(&self) -> ListQuery<'_> {
        ListQuery { prefix: &self.prefix, delimiter: None, start_after: self.start_after.as_deref() }
    }
}

/// One source's keys in the bucket, remembered across polls and served as
/// a tgftp-style ring ([`AwsRing::listing`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AwsRing {
    /// By key time; only the source's own keys.
    keys: BTreeMap<DateTime<Utc>, S3Object>,
}

impl AwsRing {
    /// The listings a poll at `now` needs for `product` (`N0B`) at site
    /// `icao`: with no keys yet, each hour of the last [`KEEP`]; then the
    /// hours from the newest key's to now's (one, or two across an hour),
    /// starting after the newest key, so a poll costs one small request.
    pub fn queries(&self, icao: &str, product: &str, now: DateTime<Utc>) -> Vec<HourQuery> {
        let newest = self.keys.last_key_value().filter(|(t, _)| **t > now - KEEP);
        let (from, start_after) = match newest {
            Some((t, object)) => (*t, Some(object.key.clone())),
            None => (now - KEEP, None),
        };
        let mut out = Vec::new();
        let mut hour = from;
        loop {
            let prefix = hour_prefix(icao, product, hour);
            if out.last().is_none_or(|q: &HourQuery| q.prefix != prefix) {
                out.push(HourQuery { prefix, start_after: start_after.clone() });
            }
            if hour >= now {
                break;
            }
            hour = (hour + Duration::hours(1)).min(now);
        }
        out
    }

    /// Adds the listed `objects` that are `product`'s at site `icao`, and
    /// forgets keys sent before `now` − [`KEEP`].
    pub fn merge(&mut self, icao: &str, product: &str, objects: impl IntoIterator<Item = S3Object>, now: DateTime<Utc>) {
        for object in objects {
            if let Some(k) = AwsKey::parse(&object.key)
                && k.is_site(icao)
                && k.product.eq_ignore_ascii_case(product)
            {
                self.keys.insert(k.time, object);
            }
        }
        let oldest = now - KEEP;
        self.keys.retain(|t, _| *t > oldest);
    }

    /// The newest key's name.
    pub fn newest_key(&self) -> Option<&str> {
        self.keys.last_key_value().map(|(_, o)| o.key.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn mtime(t: DateTime<Utc>, object: &S3Object) -> DateTime<Utc> {
        object.last_modified.unwrap_or(t)
    }

    /// The keys as ring slots, newest first ([`ring_seq`]; of two keys in
    /// one slot, the newer), with `sn.last` at the newest.
    pub fn listing(&self) -> RingListing {
        let mut seen = std::collections::HashSet::new();
        let newest_first: Vec<RingEntry> = self
            .keys
            .iter()
            .rev()
            .filter_map(|(t, o)| {
                let seq = ring_seq(*t);
                seen.insert(seq).then(|| RingEntry { seq, size: Some(o.size_bytes), mtime: Self::mtime(*t, o) })
            })
            .collect();
        let last = newest_first.first().map(|e| ListEntry { name: FileName::Last, size: e.size, mtime: e.mtime });
        RingListing { newest_first, last, malformed: 0 }
    }

    /// The key in slot `seq`: the newest key there.
    pub fn key_at(&self, seq: u16) -> Option<&S3Object> {
        self.keys.iter().rev().find(|(t, _)| ring_seq(**t) == seq).map(|(_, o)| o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: &str = include_str!("../tests/data/archive/aws_tbw_n0b_2022092819.xml");
    const PAGE1: &str = include_str!("../tests/data/archive/aws_page1.xml");
    const PAGE2: &str = include_str!("../tests/data/archive/aws_page2.xml");
    const PRODUCTS: &str = include_str!("../tests/data/archive/aws_tbw_products.xml");

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn listings_and_pages() {
        let hour = S3Page::parse(HOUR).unwrap();
        assert_eq!(hour.keys.len(), 18);
        assert_eq!(
            hour.keys[0],
            S3Object {
                key: "TBW_N0B_2022_09_28_19_01_42".to_owned(),
                size_bytes: 385624,
                last_modified: Some(at("2022-09-28T19:02:12Z")),
            }
        );
        assert_eq!(hour.next, None);

        let page1 = S3Page::parse(PAGE1).unwrap();
        assert_eq!(page1.keys.len(), 3);
        assert_eq!(
            page1.next.as_deref(),
            Some("11y/hfjWGkcpfdz05NX5oFa/dZnnz6No2X1lHuLQlJlDlXS5NlA06PmcypeI80zUaUAcibwtoJ/fsqXqCsHClvA==")
        );
        assert_eq!(query_encode(page1.next.as_deref().unwrap()).matches('%').count(), 5, "/ and = encoded");
        let page2 = S3Page::parse(PAGE2).unwrap();
        assert_eq!(page2.keys[0].key, "TBW_N0B_2022_09_28_19_11_36");
        assert_eq!(
            page1.keys.iter().chain(&page2.keys).map(|k| &k.key).collect::<Vec<_>>(),
            hour.keys[..6].iter().map(|k| &k.key).collect::<Vec<_>>()
        );

        let products = S3Page::parse(PRODUCTS).unwrap();
        assert_eq!(products.prefixes.len(), 100);
        assert!(products.prefixes.contains(&"TBW_N0B_2".to_owned()));
        assert!(S3Page::parse("<html>error</html>").is_err());
    }

    #[test]
    fn list_all_follows_tokens_and_builds_urls() {
        let q = ListQuery { prefix: "TBW_N0B_2022_09_28_19", delimiter: None, start_after: Some("TBW_N0B_2022_09_28_19_01_42") };
        let mut urls = Vec::new();
        let page = q
            .list_all::<NotAListing>(AWS_BASE, 2, |url| {
                urls.push(url.to_owned());
                Ok(if urls.len() == 1 { PAGE1 } else { PAGE2 }.to_owned())
            })
            .unwrap();
        assert_eq!(page.keys.len(), 6, "two pages: the second is truncated too, and the cap stops it");
        assert_eq!(urls.len(), 2);
        assert_eq!(
            urls[0],
            "https://unidata-nexrad-level3.s3.amazonaws.com/?list-type=2&prefix=TBW_N0B_2022_09_28_19\
             &start-after=TBW_N0B_2022_09_28_19_01_42"
        );
        assert!(urls[1].contains("&continuation-token=11y%2Fhfj"), "{}", urls[1]);
        let delimited = ListQuery { prefix: "TBW_", delimiter: Some("_2"), start_after: None };
        assert_eq!(delimited.url("http://x/", None), "http://x/?list-type=2&prefix=TBW_&delimiter=_2");
        let err = q.list_all::<NotAListing>(AWS_BASE, 10, |_| Ok("<Error/>".to_owned())).unwrap_err();
        assert!(err.to_string().starts_with("not an S3 listing"), "{err}");
    }

    #[test]
    fn keys_and_sites() {
        assert_eq!(site3("KTBW"), "TBW");
        assert_eq!(site3("TJUA"), "JUA");
        assert_eq!(site3("PGUA"), "GUA");
        assert_eq!(site3("phki"), "HKI");
        let k = AwsKey::parse("TBW_N0B_2026_12_18_21_23_19").unwrap();
        assert_eq!((k.site3.as_str(), k.product.as_str(), k.time), ("TBW", "N0B", at("2026-12-18T21:23:19Z")));
        assert!(k.is_site("KTBW") && !k.is_site("KTLX"));
        assert_eq!(AwsKey::parse("TBW_N0B_2026_12_18"), None);
        assert_eq!(AwsKey::parse("TBW_N0BX_2026_12_18_21_23_19"), None);
        assert_eq!(AwsKey::parse("TBW_N0B_2026_13_18_21_23_19"), None);
        assert_eq!(hour_prefix("KTBW", "n0b", at("2026-12-18T21:59:59Z")), "TBW_N0B_2026_12_18_21");
    }

    const LIVE_HOUR: &str = include_str!("../tests/data/aws/tbw_n0b_hour.xml");
    const LIVE_START_AFTER: &str = include_str!("../tests/data/aws/tbw_n0b_start_after.xml");

    #[test]
    fn keys_become_ring_slots_with_fixed_seqs() {
        let now = at("2026-12-19T03:00:30Z");
        let mut ring = AwsRing::default();
        let hour = S3Page::parse(LIVE_HOUR).unwrap();
        assert_eq!(hour.keys.len(), 21);
        ring.merge("KTBW", "N0B", hour.keys.clone(), now);
        let listing = ring.listing();
        assert_eq!(listing.newest_first.len(), 21);
        let newest = listing.newest_first[0];
        let t = at("2026-12-19T02:58:56Z");
        assert_eq!(newest.seq, ring_seq(t));
        assert_eq!(newest.seq, ((t.timestamp() / 30) % 251) as u16);
        assert_eq!(newest.size, Some(hour.keys[20].size_bytes));
        assert_eq!(Some(newest.mtime), hour.keys[20].last_modified);
        assert_eq!(listing.last.unwrap().mtime, newest.mtime, "sn.last is the newest");
        assert_eq!(ring.key_at(newest.seq).unwrap().key, "TBW_N0B_2026_12_19_02_58_56");
        assert_eq!(ring.newest_key(), Some("TBW_N0B_2026_12_19_02_58_56"));
        // Another site's and another product's keys are not this source's.
        let mut other = AwsRing::default();
        other.merge("KTLX", "N0B", hour.keys.clone(), now);
        other.merge("KTBW", "N0G", hour.keys, now);
        assert!(other.is_empty());
    }

    #[test]
    fn listings_across_an_hour_keep_their_seqs() {
        let mut ring = AwsRing::default();
        let first = at("2026-12-19T03:00:30Z");
        assert_eq!(
            ring.queries("KTBW", "N0B", first).iter().map(|q| q.prefix.as_str()).collect::<Vec<_>>(),
            ["TBW_N0B_2026_12_19_01", "TBW_N0B_2026_12_19_02", "TBW_N0B_2026_12_19_03"],
            "the last two hours, cold"
        );
        assert!(ring.queries("KTBW", "N0B", first).iter().all(|q| q.start_after.is_none()));
        ring.merge("KTBW", "N0B", S3Page::parse(LIVE_HOUR).unwrap().keys, first);
        let before: Vec<_> = ring.listing().newest_first.iter().map(|e| (e.seq, e.mtime)).collect();

        // The next hour, polled after the newest key: two prefixes at the
        // hour's turn, starting after it.
        let later = at("2026-12-19T03:53:00Z");
        let queries = ring.queries("KTBW", "N0B", later);
        assert_eq!(
            queries,
            [
                HourQuery { prefix: "TBW_N0B_2026_12_19_02".into(), start_after: Some("TBW_N0B_2026_12_19_02_58_56".into()) },
                HourQuery { prefix: "TBW_N0B_2026_12_19_03".into(), start_after: Some("TBW_N0B_2026_12_19_02_58_56".into()) },
            ]
        );
        let page = S3Page::parse(LIVE_START_AFTER).unwrap();
        assert_eq!(page.keys.len(), 8);
        ring.merge("KTBW", "N0B", page.keys, later);
        let after = ring.listing();
        assert_eq!(ring.newest_key(), Some("TBW_N0B_2026_12_19_03_51_58"));
        assert_eq!(after.newest_first[0].seq, ring_seq(at("2026-12-19T03:51:58Z")));
        for (seq, mtime) in before {
            assert!(after.newest_first.iter().any(|e| e.seq == seq && e.mtime == mtime), "slot {seq} kept");
        }
        // Then one small request.
        let steady = ring.queries("KTBW", "N0B", at("2026-12-19T03:55:00Z"));
        assert_eq!(steady.len(), 1);
        assert_eq!(steady[0].start_after.as_deref(), Some("TBW_N0B_2026_12_19_03_51_58"));
        assert!(steady[0].query().url(AWS_BASE, None).ends_with("&start-after=TBW_N0B_2026_12_19_03_51_58"));
    }

    #[test]
    fn two_hours_of_keys_do_not_wrap_onto_themselves() {
        let now = at("2026-12-19T04:00:00Z");
        let objects = (0..240).map(|i| {
            let t = now - Duration::seconds(30 * i);
            S3Object { key: format!("TBW_N0B_{}", t.format("%Y_%m_%d_%H_%M_%S")), size_bytes: 1, last_modified: Some(t) }
        });
        let mut ring = AwsRing::default();
        ring.merge("KTBW", "N0B", objects, now);
        let listing = ring.listing();
        assert_eq!(listing.newest_first.len(), 240, "every key has a slot of its own");
        // Keys older than two hours go.
        ring.merge("KTBW", "N0B", [], now + Duration::minutes(30));
        assert_eq!(ring.listing().newest_first.len(), 180);
        assert!(ring.queries("KTBW", "N0B", now + Duration::hours(3))[0].start_after.is_none(), "all gone: cold again");
    }
}
