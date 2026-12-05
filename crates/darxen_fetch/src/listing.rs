//! Parsing `tgftp` directory listings and ordering the `sn.NNNN` ring.
//!
//! Each `SI.<site>` directory is a ring buffer of [`RING_SIZE`] files,
//! `sn.0000` … `sn.0250`. Each new product overwrites the slot after the
//! previous one (wrapping from `sn.0250` to `sn.0000`), and `sn.last` is a
//! hard link to the newest slot. Along the ring, modification times step
//! forward and jump back once, where the newest slot meets the oldest.
//!
//! Listings are Unix `ls -l` style with minute-resolution times in UTC:
//!
//! ```text
//! -rw-r--r--   1 205      10001       28727 Nov 10 03:22 sn.0086
//! -rw-r--r--   2 205      10001       28250 Nov 10 03:27 sn.last
//! -rw-r--r--   1 205      10001       19269 Nov  9  2025 sn.0249
//! ```
//!
//! The year is left out for recent files and has to be inferred from the
//! time of the listing.
//!
//! Over HTTPS the same directory is an Apache index page
//! ([`RingListing::from_index_html`]), with full dates but sizes rounded to `95K`, so
//! its entries have no size.

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};

/// Slots in a product ring: `sn.0000` … `sn.0250`.
pub const RING_SIZE: u16 = 251;

/// Which file a listing line names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileName {
    /// `sn.NNNN`, a ring slot.
    Seq(u16),
    /// `sn.last`, a link to the newest slot.
    Last,
}

/// One parsed listing line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    pub name: FileName,
    /// Exact size in bytes; `None` where the listing rounds it (HTTPS).
    pub size: Option<u64>,
    /// Modification time, UTC, to the minute (or day, for old files).
    pub mtime: DateTime<Utc>,
}

/// One ring slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingEntry {
    pub seq: u16,
    /// Exact size in bytes; `None` where the listing rounds it (HTTPS).
    pub size: Option<u64>,
    pub mtime: DateTime<Utc>,
}

impl RingEntry {
    /// The file name on the server: `sn.0142`.
    pub fn file_name(&self) -> String {
        seq_file_name(self.seq)
    }
}

/// `sn.0142` for slot 142.
pub fn seq_file_name(seq: u16) -> String {
    format!("sn.{seq:04}")
}

/// Why a line was not a ring file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineError {
    /// Blank, `total N`, a directory, or a link: not a regular file.
    NotAFile,
    /// A regular file other than `sn.NNNN` / `sn.last`.
    OtherFile(String),
    /// Looked like a listing line but a field did not parse.
    Malformed(&'static str),
}

/// A directory's ring, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingListing {
    /// Ring slots from newest to oldest.
    pub newest_first: Vec<RingEntry>,
    /// The `sn.last` line, if listed.
    pub last: Option<ListEntry>,
    /// Lines that looked like files but could not be parsed.
    pub malformed: usize,
}

impl RingListing {
    /// The newest slot.
    pub fn newest(&self) -> Option<&RingEntry> {
        self.newest_first.first()
    }

    /// The slot with the latest modification time, ignoring `sn.last` and
    /// the ring order: for rings written rarely and out of step with any
    /// `sn.last` (the free text messages, `DS.75ftm`, where most sites have
    /// none). Ties go to the slot first in [`newest_first`](Self::newest_first).
    pub fn newest_by_mtime(&self) -> Option<&RingEntry> {
        self.newest_first.iter().reduce(|best, e| if e.mtime > best.mtime { e } else { best })
    }
}

/// A site directory (`SI.ktbw/`) in a product directory's listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteDir {
    /// ICAO id, upper case: `KTBW`.
    pub site: String,
    /// When a file in it was last written, to the minute.
    pub mtime: DateTime<Utc>,
}

impl SiteDir {
    /// The `SI.<site>` directories of a product directory's `LIST` response
    /// (`drwxr-xr-x 2 205 10001 4096 Nov 30 23:05 SI.kdgx`), by site.
    pub fn from_ftp_lines<S: AsRef<str>>(lines: &[S], now: DateTime<Utc>) -> Vec<SiteDir> {
        let mut sites: Vec<SiteDir> = lines
            .iter()
            .filter_map(|line| {
                let fields: Vec<&str> = line.as_ref().split_whitespace().collect();
                if fields.len() != 9 || !fields[0].starts_with('d') {
                    return None;
                }
                let site = site_of_dir(fields[8])?;
                let mtime = parse_mtime(fields[5], fields[6], fields[7], now).ok()?;
                Some(SiteDir { site, mtime })
            })
            .collect();
        sites.sort_by(|a, b| a.site.cmp(&b.site));
        sites
    }

    /// The `SI.<site>/` rows of a product directory's Apache index page, by
    /// site. `None` when the page is not a directory index.
    pub fn from_index_html(html: &str) -> Option<Vec<SiteDir>> {
        if !html.contains("<title>Index of /") {
            return None;
        }
        const LINK: &str = "<a href=\"";
        let mut sites: Vec<SiteDir> = html
            .lines()
            .filter_map(|line| {
                let start = line.find(LINK)? + LINK.len();
                let rest = &line[start..];
                let end = rest.find('"')?;
                let site = site_of_dir(&rest[..end])?;
                let after = rest[end..].find("</a>").map_or("", |i| &rest[end + i..]);
                let text = strip_tags(after);
                let words: Vec<&str> = text.split_whitespace().collect();
                let mtime = words.windows(2).find_map(|w| parse_index_time(w[0], w[1]))?;
                Some(SiteDir { site, mtime })
            })
            .collect();
        sites.sort_by(|a, b| a.site.cmp(&b.site));
        Some(sites)
    }
}

/// `KTBW` for `SI.ktbw` or `SI.ktbw/`.
fn site_of_dir(name: &str) -> Option<String> {
    let id = name.strip_prefix("SI.")?.trim_end_matches('/');
    (id.len() == 4 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_ascii_uppercase())
}

impl ListEntry {
    /// Parses one `LIST` line. `now` (the time of the listing) supplies the
    /// year for lines that show `HH:MM` instead of one.
    pub fn from_ftp_line(line: &str, now: DateTime<Utc>) -> Result<ListEntry, LineError> {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some(perms) = fields.first() else { return Err(LineError::NotAFile) };
        if !perms.starts_with('-') {
            return Err(LineError::NotAFile); // "total N", directories, symlinks
        }
        if fields.len() < 9 {
            return Err(LineError::Malformed("expected 9 fields"));
        }
        // Names never contain spaces here; anything after the 9th field is junk.
        let name = parse_file_name(fields[8])?;
        if fields.len() > 9 {
            return Err(LineError::Malformed("trailing fields"));
        }
        let size = fields[4].parse().map_err(|_| LineError::Malformed("size"))?;
        let mtime = parse_mtime(fields[5], fields[6], fields[7], now)?;
        Ok(ListEntry { name, size: Some(size), mtime })
    }
}

/// `sn.last` or `sn.NNNN` within the ring.
fn parse_file_name(name: &str) -> Result<FileName, LineError> {
    if name == "sn.last" {
        return Ok(FileName::Last);
    }
    match name.strip_prefix("sn.") {
        Some(digits) if digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()) => {
            let seq: u16 = digits.parse().map_err(|_| LineError::Malformed("sequence number"))?;
            if seq >= RING_SIZE {
                return Err(LineError::Malformed("sequence number beyond the ring"));
            }
            Ok(FileName::Seq(seq))
        }
        _ => Err(LineError::OtherFile(name.to_owned())),
    }
}

/// `Nov 10 03:22` (year inferred) or `Nov  9 2025` (midnight).
fn parse_mtime(month: &str, day: &str, time_or_year: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, LineError> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS
        .iter()
        .position(|m| m.eq_ignore_ascii_case(month))
        .ok_or(LineError::Malformed("month"))? as u32
        + 1;
    let day: u32 = day.parse().map_err(|_| LineError::Malformed("day"))?;

    if let Some((h, m)) = time_or_year.split_once(':') {
        let hour: u32 = h.parse().map_err(|_| LineError::Malformed("hour"))?;
        let minute: u32 = m.parse().map_err(|_| LineError::Malformed("minute"))?;
        // `ls` shows times for files from the last six months, so the year
        // is the latest one that does not put the file in the future. A day
        // of slack absorbs clock skew between us and the server.
        let latest_allowed = now + Duration::days(1);
        for year in [now.year(), now.year() - 1, now.year() - 2] {
            let Some(t) = NaiveDate::from_ymd_opt(year, month, day).and_then(|d| d.and_hms_opt(hour, minute, 0))
            else {
                continue; // Feb 29 outside a leap year, or a bad hour
            };
            let t = Utc.from_utc_datetime(&t);
            if t <= latest_allowed {
                return Ok(t);
            }
        }
        Err(LineError::Malformed("date"))
    } else {
        let year: i32 = time_or_year.parse().map_err(|_| LineError::Malformed("year"))?;
        NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|t| Utc.from_utc_datetime(&t))
            .ok_or(LineError::Malformed("date"))
    }
}

impl RingListing {
    /// Parses a whole `LIST` response and orders the ring newest first.
    pub fn from_ftp_lines<S: AsRef<str>>(lines: &[S], now: DateTime<Utc>) -> RingListing {
        let mut entries = Vec::new();
        let mut malformed = 0;
        for line in lines {
            match ListEntry::from_ftp_line(line.as_ref(), now) {
                Ok(entry) => entries.push(entry),
                Err(LineError::Malformed(_)) => malformed += 1,
                Err(LineError::NotAFile | LineError::OtherFile(_)) => {}
            }
        }
        RingListing { malformed, ..Self::from_entries(entries) }
    }

    /// Parses an Apache index page of a ring directory (the HTTPS listing) and
    /// orders the ring newest first. Rows look like
    ///
    /// ```text
    /// <tr><td><a href="sn.0001">sn.0001</a></td><td align="right">25-Nov-2026 18:27  </td><td align="right"> 95K</td></tr>
    /// ```
    ///
    /// Times are UTC, to the minute; the rounded sizes are ignored. `None` when
    /// the page is not a directory index at all (a login or captive portal
    /// page), which must not pass for an empty ring.
    pub fn from_index_html(html: &str) -> Option<RingListing> {
        if !html.contains("<title>Index of /") {
            return None;
        }
        let mut entries = Vec::new();
        let mut malformed = 0;
        for line in html.lines() {
            match parse_index_row(line) {
                Ok(entry) => entries.push(entry),
                Err(LineError::Malformed(_)) => malformed += 1,
                Err(LineError::NotAFile | LineError::OtherFile(_)) => {}
            }
        }
        Some(RingListing { malformed, ..Self::from_entries(entries) })
    }
}

/// One index row: the `href` names the file, and the first
/// `DD-Mon-YYYY HH:MM` after the link is its time.
fn parse_index_row(line: &str) -> Result<ListEntry, LineError> {
    const LINK: &str = "<a href=\"";
    let Some(start) = line.find(LINK).map(|i| i + LINK.len()) else { return Err(LineError::NotAFile) };
    let rest = &line[start..];
    let Some(end) = rest.find('"') else { return Err(LineError::NotAFile) };
    let href = &rest[..end];
    if !href.starts_with("sn.") {
        return Err(LineError::NotAFile); // parent directory, sort links
    }
    let name = parse_file_name(href)?;
    let after = rest[end..].find("</a>").map_or("", |i| &rest[end + i..]);
    let text = strip_tags(after);
    let words: Vec<&str> = text.split_whitespace().collect();
    let mtime = words
        .windows(2)
        .find_map(|w| parse_index_time(w[0], w[1]))
        .ok_or(LineError::Malformed("date"))?;
    Ok(ListEntry { name, size: None, mtime })
}

/// Text with every `<…>` tag replaced by a space.
fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// `25-Nov-2026` `18:27`.
fn parse_index_time(date: &str, time: &str) -> Option<DateTime<Utc>> {
    let t = chrono::NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%d-%b-%Y %H:%M").ok()?;
    Some(Utc.from_utc_datetime(&t))
}

impl RingListing {
    /// Orders listed files into the ring, newest first, whatever order they
    /// were listed in. `malformed` is left at 0 for the caller.
    pub fn from_entries(entries: Vec<ListEntry>) -> RingListing {
        let mut slots: Vec<Option<RingEntry>> = vec![None; RING_SIZE as usize];
        let mut last = None;
        for entry in entries {
            match entry {
                ListEntry { name: FileName::Seq(seq), size, mtime } => {
                    slots[seq as usize] = Some(RingEntry { seq, size, mtime });
                }
                entry @ ListEntry { name: FileName::Last, .. } => last = Some(entry),
            }
        }
        let newest_first = match newest_slot(&slots, last.as_ref()) {
            Some(newest) => (0..RING_SIZE)
                .filter_map(|back| slots[((newest + RING_SIZE - back) % RING_SIZE) as usize])
                .collect(),
            None => Vec::new(),
        };
        RingListing { newest_first, last, malformed: 0 }
    }
}

/// The slot most recently written, by (in order of preference):
///
/// 1. `sn.last`: the one slot with the same time and size (time alone
///    when the listing has no sizes);
/// 2. the ring break: the only slot whose next present slot is older;
/// 3. the newest time, taking the end of the run if several slots share it.
fn newest_slot(slots: &[Option<RingEntry>], last: Option<&ListEntry>) -> Option<u16> {
    let present: Vec<RingEntry> = slots.iter().flatten().copied().collect();
    let newest_time = present.iter().map(|e| e.mtime).max()?;
    let at_newest_time: Vec<u16> = present.iter().filter(|e| e.mtime == newest_time).map(|e| e.seq).collect();

    if let Some(last) = last {
        let linked: Vec<u16> = present
            .iter()
            .filter(|e| e.mtime == last.mtime && e.size == last.size)
            .map(|e| e.seq)
            .collect();
        if let [seq] = linked[..] {
            return Some(seq);
        }
    }

    // Each present slot paired with the next present slot around the ring.
    let breaks: Vec<u16> = present
        .iter()
        .zip(present.iter().cycle().skip(1))
        .filter(|(a, b)| b.mtime < a.mtime)
        .map(|(a, _)| a.seq)
        .collect();
    if let [seq] = breaks[..] {
        return Some(seq);
    }

    // A run of equal times (several products in one minute): the run's end.
    at_newest_time
        .iter()
        .copied()
        .find(|&seq| !at_newest_time.contains(&((seq + 1) % RING_SIZE)))
        .or_else(|| at_newest_time.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn line(seq: &str, size: u64, when: &str) -> String {
        format!("-rw-r--r--   1 205      10001  {size:>10} {when} {seq}")
    }

    #[test]
    fn parses_recent_and_dated_lines() {
        let now = at("2026-11-10T03:29:00Z");
        let e = ListEntry::from_ftp_line(
            "-rw-r--r--   1 205      10001       28727 Nov 10 03:22 sn.0086",
            now,
        )
        .unwrap();
        assert_eq!(e, ListEntry { name: FileName::Seq(86), size: Some(28727), mtime: at("2026-11-10T03:22:00Z") });
        let e = ListEntry::from_ftp_line("-rw-r--r-- 1 1002 1002 23841 Nov 09 21:35 sn.0142", now).unwrap();
        assert_eq!(e, ListEntry { name: FileName::Seq(142), size: Some(23841), mtime: at("2026-11-09T21:35:00Z") });
        let e = ListEntry::from_ftp_line(
            "-rw-r--r--   2 205      10001       28250 Nov 10 03:27 sn.last",
            now,
        )
        .unwrap();
        assert_eq!(e.name, FileName::Last);
        let e = ListEntry::from_ftp_line(
            "-rw-r--r--   1 205      10001       19269 Nov  9  2025 sn.0249",
            now,
        )
        .unwrap();
        assert_eq!(e.mtime, at("2025-11-09T00:00:00Z"));
        // A recent time later in the year than now belongs to last year.
        let e = ListEntry::from_ftp_line(&line("sn.0001", 1, "Dec 25 12:00"), now).unwrap();
        assert_eq!(e.mtime, at("2025-12-25T12:00:00Z"));
    }

    #[test]
    fn year_rolls_back_across_new_year() {
        let now = at("2027-01-01T00:03:00Z");
        let dec = ListEntry::from_ftp_line(&line("sn.0250", 1, "Dec 31 23:58"), now).unwrap();
        let jan = ListEntry::from_ftp_line(&line("sn.0000", 1, "Jan  1 00:02"), now).unwrap();
        assert_eq!(dec.mtime, at("2026-12-31T23:58:00Z"));
        assert_eq!(jan.mtime, at("2027-01-01T00:02:00Z"));
        // Server clock slightly ahead of ours: still this year, not last.
        let ahead = ListEntry::from_ftp_line(&line("sn.0001", 1, "Jan  1 00:30"), now).unwrap();
        assert_eq!(ahead.mtime, at("2027-01-01T00:30:00Z"));
        // Feb 29 seen in a non-leap year is from the last leap year.
        let leap = ListEntry::from_ftp_line(&line("sn.0002", 1, "Feb 29 10:00"), at("2029-03-01T00:00:00Z")).unwrap();
        assert_eq!(leap.mtime, at("2028-02-29T10:00:00Z"));
    }

    #[test]
    fn non_ring_and_malformed_lines() {
        let now = at("2026-11-10T03:29:00Z");
        assert_eq!(ListEntry::from_ftp_line("total 6012", now), Err(LineError::NotAFile));
        assert_eq!(ListEntry::from_ftp_line("", now), Err(LineError::NotAFile));
        assert_eq!(
            ListEntry::from_ftp_line("drwxr-xr-x 2 0 0 4096 Nov 10 03:22 SI.ktbw", now),
            Err(LineError::NotAFile)
        );
        assert_eq!(
            ListEntry::from_ftp_line("lrwxrwxrwx 1 0 0 7 Nov 10 03:22 sn.last -> sn.0086", now),
            Err(LineError::NotAFile)
        );
        assert_eq!(
            ListEntry::from_ftp_line(&line("README", 10, "Nov 10 03:22"), now),
            Err(LineError::OtherFile("README".into()))
        );
        for bad in [
            "-rw-r--r-- 1 205 10001 28727 Nov 10 sn.0086",          // missing time
            "-rw-r--r-- 1 205 10001 big Nov 10 03:22 sn.0086",      // size
            "-rw-r--r-- 1 205 10001 28727 Foo 10 03:22 sn.0086",    // month
            "-rw-r--r-- 1 205 10001 28727 Nov 31 03:22 sn.0086",    // day
            "-rw-r--r-- 1 205 10001 28727 Nov 10 25:22 sn.0086",    // hour
            "-rw-r--r-- 1 205 10001 28727 Nov 10 03:22 sn.0251",    // beyond the ring
            "-rw-r--r-- 1 205 10001 28727 Nov 10 03:22 sn.0086 x",  // trailing junk
        ] {
            assert!(matches!(ListEntry::from_ftp_line(bad, now), Err(LineError::Malformed(_))), "{bad}");
        }
        let listing = RingListing::from_ftp_lines(
            &["total 3", "-rw-r--r-- 1 205 10001 big Nov 10 03:22 sn.0086", &line("sn.0001", 5, "Nov 10 03:00")],
            now,
        );
        assert_eq!((listing.malformed, listing.newest_first.len()), (1, 1));
    }

    #[test]
    fn real_listing_orders_from_sn_last_backwards() {
        // Excerpt of KTBW DS.p94r0 at 2026-11-10 03:29 UTC.
        let now = at("2026-11-10T03:29:00Z");
        let lines = [
            "-rw-r--r--   1 205      10001       18664 Nov  9 21:44 sn.0000",
            "-rw-r--r--   1 205      10001       18793 Nov  9 21:49 sn.0001",
            "-rw-r--r--   1 205      10001       28726 Nov 10 03:18 sn.0085",
            "-rw-r--r--   1 205      10001       28727 Nov 10 03:22 sn.0086",
            "-rw-r--r--   2 205      10001       28250 Nov 10 03:27 sn.0087",
            "-rw-r--r--   1 205      10001       19100 Nov  8 23:01 sn.0088",
            "-rw-r--r--   1 205      10001       19269 Nov  9 21:36 sn.0249",
            "-rw-r--r--   1 205      10001       18990 Nov  9 21:40 sn.0250",
            "-rw-r--r--   2 205      10001       28250 Nov 10 03:27 sn.last",
        ];
        let listing = RingListing::from_ftp_lines(&lines, now);
        let order: Vec<u16> = listing.newest_first.iter().map(|e| e.seq).collect();
        assert_eq!(order, [87, 86, 85, 1, 0, 250, 249, 88]);
        assert_eq!(listing.newest().unwrap().mtime, at("2026-11-10T03:27:00Z"));
        assert!(listing.last.is_some());
        let times: Vec<_> = listing.newest_first.iter().map(|e| e.mtime).collect();
        assert!(times.windows(2).all(|w| w[0] >= w[1]), "newest first");
    }

    #[test]
    fn wraps_from_sn_0250_to_sn_0000() {
        let now = at("2026-11-10T12:00:00Z");
        let mut lines: Vec<String> = (245u16..=250)
            .map(|s| line(&format!("sn.{s:04}"), 100 + u64::from(s), &format!("Nov 10 11:{:02}", s - 240)))
            .collect();
        lines.push(line("sn.0000", 7, "Nov 10 11:20"));
        lines.push(line("sn.0001", 8, "Nov 10 11:25"));
        lines.push(line("sn.0002", 9, "Nov  9 09:00")); // oldest survivor of the previous lap
        let order: Vec<u16> = RingListing::from_ftp_lines(&lines, now).newest_first.iter().map(|e| e.seq).collect();
        assert_eq!(order, [1, 0, 250, 249, 248, 247, 246, 245, 2]);
    }

    #[test]
    fn wrap_across_new_year() {
        let now = at("2027-01-01T00:10:00Z");
        let lines = [
            line("sn.0249", 1, "Dec 31 23:50"),
            line("sn.0250", 2, "Dec 31 23:55"),
            line("sn.0000", 3, "Jan  1 00:00"),
            line("sn.0001", 4, "Jan  1 00:05"),
            line("sn.0002", 5, "Dec 30 04:00"),
        ];
        let listing = RingListing::from_ftp_lines(&lines, now);
        let order: Vec<u16> = listing.newest_first.iter().map(|e| e.seq).collect();
        assert_eq!(order, [1, 0, 250, 249, 2]);
        assert_eq!(listing.newest_first[2].mtime, at("2026-12-31T23:55:00Z"));
    }

    #[test]
    fn same_minute_products_use_sn_last_then_ring_order() {
        let now = at("2026-11-10T12:00:00Z");
        let mut lines = vec![
            line("sn.0010", 50, "Nov 10 11:50"),
            line("sn.0011", 51, "Nov 10 11:51"),
            line("sn.0012", 52, "Nov 10 11:51"), // SAILS: two scans in one minute
            line("sn.0013", 53, "Nov  9 08:00"),
        ];
        let order = |lines: &[String]| {
            RingListing::from_ftp_lines(lines, now).newest_first.iter().map(|e| e.seq).collect::<Vec<_>>()
        };
        assert_eq!(order(&lines), [12, 11, 10, 13]);
        lines.push(line("sn.last", 52, "Nov 10 11:51"));
        assert_eq!(order(&lines), [12, 11, 10, 13]);

        // A full ring with no break (every slot written in the same minute,
        // e.g. a backfill): sn.last decides.
        let full: Vec<String> = (0..RING_SIZE)
            .map(|s| line(&format!("sn.{s:04}"), u64::from(s), "Nov 10 11:00"))
            .chain([line("sn.last", 17, "Nov 10 11:00")])
            .collect();
        let listing = RingListing::from_ftp_lines(&full, now);
        assert_eq!(listing.newest_first.len(), RING_SIZE as usize);
        assert_eq!(listing.newest_first[..3].iter().map(|e| e.seq).collect::<Vec<_>>(), [17, 16, 15]);
        assert_eq!(listing.newest_first.last().unwrap().seq, 18);
    }

    const INDEX: &str = include_str!("../tests/data/index_ktbw_p99v0.html");
    const LIST: &str = include_str!("../tests/data/list_ktbw_p99v0.txt");

    #[test]
    fn index_page_orders_the_ring_like_the_ftp_listing() {
        // Both saved at 2026-11-26 01:38 UTC.
        let ftp = RingListing::from_ftp_lines(&LIST.lines().collect::<Vec<_>>(), at("2026-11-26T01:38:00Z"));
        let https = RingListing::from_index_html(INDEX).expect("an index page");
        assert_eq!(https.malformed, 0);
        assert_eq!(https.newest_first.len(), 22, "parent and sort-link rows are not files");
        let key = |l: &RingListing| l.newest_first.iter().map(|e| (e.seq, e.mtime)).collect::<Vec<_>>();
        assert_eq!(key(&https), key(&ftp));
        assert_eq!(https.newest().unwrap().seq, 153, "the wrap point");
        assert!(https.newest_first.iter().all(|e| e.size.is_none()));
        assert!(ftp.newest_first.iter().all(|e| e.size.is_some()));
        assert_eq!(https.last.as_ref().map(|l| (l.mtime, l.size)), Some((at("2026-11-26T01:37:00Z"), None)));

        // Order on the page does not matter.
        let mut lines: Vec<&str> = INDEX.lines().collect();
        lines.reverse();
        assert_eq!(key(&RingListing::from_index_html(&lines.join("\n")).unwrap()), key(&ftp));
    }

    #[test]
    fn index_rows_beyond_the_ring_or_without_a_date_are_malformed() {
        let row = |name: &str, when: &str| {
            format!(r#"<tr><td><a href="{name}">{name}</a></td><td align="right">{when}  </td><td align="right"> 95K</td></tr>"#)
        };
        let page = [
            "<title>Index of /SL.us008001/DF.of/DC.radar/DS.p99v0/SI.ktbw</title>".to_owned(),
            row("sn.0251", "25-Nov-2026 18:27"),
            row("sn.0001", "yesterday"),
            row("sn.0002", "25-Nov-2026 18:27"),
            row("README", "25-Nov-2026 18:27"),
        ]
        .join("\n");
        let listing = RingListing::from_index_html(&page).unwrap();
        assert_eq!(listing.malformed, 2);
        assert_eq!(listing.newest_first.iter().map(|e| e.seq).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_page_that_is_not_an_index_is_not_an_empty_ring() {
        assert!(RingListing::from_index_html("<html><title>Sign in</title><form>…</form></html>").is_none());
        let empty = RingListing::from_index_html("<title>Index of /x</title>").unwrap();
        assert!(empty.newest_first.is_empty());
    }

    const FTM_INDEX: &str = include_str!("../tests/data/index_ds_75ftm.html");
    const KTBW_FTM_INDEX: &str = include_str!("../tests/data/index_ktbw_75ftm.html");

    #[test]
    fn the_free_text_directory_lists_every_site() {
        // Saved 2026-12-02 00:28 UTC.
        let sites = SiteDir::from_index_html(FTM_INDEX).expect("an index page");
        assert_eq!(sites.len(), 207);
        assert_eq!(sites[0], SiteDir { site: "KABR".into(), mtime: at("2026-12-01T16:34:00Z") });
        assert!(sites.iter().any(|s| s.site == "TDAL" && s.mtime == at("2026-12-02T02:32:00Z")));
        assert!(sites.windows(2).all(|w| w[0].site < w[1].site));
        assert!(SiteDir::from_index_html("<title>Sign in</title>").is_none());
        // And as an FTP listing.
        let now = at("2026-12-02T00:30:00Z");
        let lines = [
            "drwxr-xr-x   2 205      10001        4096 Dec  1 16:34 SI.kabr",
            "drwxr-xr-x   2 205      10001        4096 Oct 31  2017 SI.tstl",
            "-rw-r--r--   1 205      10001         148 Dec  1 16:34 README",
            "drwxr-xr-x   2 205      10001        4096 Dec  1 16:34 SI.toolong",
        ];
        assert_eq!(
            SiteDir::from_ftp_lines(&lines, now),
            [
                SiteDir { site: "KABR".into(), mtime: at("2026-12-01T16:34:00Z") },
                SiteDir { site: "TSTL".into(), mtime: at("2017-10-31T00:00:00Z") },
            ]
        );
    }

    #[test]
    fn the_newest_free_text_is_the_latest_written() {
        let listing = RingListing::from_index_html(KTBW_FTM_INDEX).unwrap();
        assert_eq!(listing.newest_by_mtime().map(|e| (e.seq, e.mtime)), Some((44, at("2026-11-05T12:05:00Z"))));
        // Without `sn.last`, where the ring has no single break.
        let now = at("2026-12-01T00:00:00Z");
        let lines = [
            line("sn.0007", 1, "Nov 30 23:05"),
            line("sn.0008", 1, "Sep  2 10:00"),
            line("sn.0120", 1, "Nov 25 17:43"),
            line("sn.0121", 1, "Mar  1  2025"),
        ];
        let listing = RingListing::from_ftp_lines(&lines, now);
        assert!(listing.last.is_none());
        assert_eq!(listing.newest_by_mtime().map(|e| e.seq), Some(7));
        assert!(RingListing::from_ftp_lines::<&str>(&[], now).newest_by_mtime().is_none());
    }

    #[test]
    fn empty_and_last_only_listings() {
        let now = at("2026-11-10T12:00:00Z");
        assert!(RingListing::from_ftp_lines::<&str>(&[], now).newest_first.is_empty());
        let only_last = RingListing::from_ftp_lines(&[line("sn.last", 9, "Nov 10 11:00")], now);
        assert!(only_last.newest_first.is_empty() && only_last.last.is_some());
    }
}
