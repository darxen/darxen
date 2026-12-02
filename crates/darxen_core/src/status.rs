//! What a radar says about itself: the Free Text Message (FTM, product 75),
//! a short bulletin a radar's office sends when it goes down, is about to,
//! or comes back, and the General Status Message (GSM, product 2), the
//! RPG's hourly report of the radar's operating state.
//!
//! An FTM is plain text after its WMO heading and AWIPS id:
//!
//! ```text
//! NOUS62 KTBW 051205\r\r\n
//! FTMTBW\r\r\n
//! Message Date:  Nov 05 2026 12:05:16
//!
//! KTBW WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z.
//! ```
//!
//! TDWR bulletins have no `Message Date:` line, so their time is the time
//! the server listed the file. The text is kept as written: messages
//! announce outages, explain them and end them, and reading more into them
//! than their age would be guessing.
//!
//! A GSM is binary: the Message Header (ICD 2620001 Figure 3-3) with message
//! code 2, then the General Status block (RPG to Class 1 User ICD 2620001
//! Figure 3-17), 178 bytes after its `-1` divider. Bit fields there number
//! bit 15 as the least significant bit, so "bit 14" is the value `0x0002`.

use chrono::{DateTime, TimeZone, Utc};
use thiserror::Error;

use crate::radar::header::nexrad_datetime;

/// Why a status message could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StatusError {
    #[error("free text message has no text")]
    EmptyText,
    #[error("no General Status Message header within the first {searched} bytes")]
    NoGsmHeader { searched: usize },
    #[error("General Status Message is truncated: {available} of {needed} bytes")]
    Truncated { needed: usize, available: usize },
}

// -- Free Text Message --------------------------------------------------------

/// A Free Text Message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeText {
    /// ICAO id, upper case: `KTBW`.
    pub site: String,
    /// From the `Message Date:` line, else the time the file was listed.
    pub issued: DateTime<Utc>,
    /// Whether [`issued`](Self::issued) came from the message itself.
    pub dated: bool,
    /// The text with the headings and `$$` / `*****` noise removed, trailing
    /// spaces trimmed and blank lines collapsed; line breaks kept.
    pub text: String,
}

impl FreeText {
    /// The text on one line, whitespace collapsed, for a status line.
    pub fn one_line(&self) -> String {
        self.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// A message date may be this far after its file's listing time (which is
/// to the minute) and still count.
const MAX_DATE_AHEAD_MINUTES: i64 = 2;
/// And this far before it: a notice sent a little after it was written.
const MAX_DATE_BEHIND_MINUTES: i64 = 60;

/// Parses the FTM `bytes` of `site`, listed by the server at `listed_at`.
/// Its `Message Date:`, if it has one, is its time, unless that is more
/// than a few minutes after the listing time or an hour before it.
pub fn parse_ftm(site: &str, bytes: &[u8], listed_at: DateTime<Utc>) -> Result<FreeText, StatusError> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches(|c: char| c.is_whitespace() || c.is_control()))
        .map(|line| line.trim_start_matches(|c: char| c.is_control() && c != '\t'))
        .collect();

    // The WMO heading (`NOUS62 KTBW 051205`) and the AWIPS id (`FTMTBW`),
    // after any blank or NOAAPort sequence lines.
    let first = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(lines.len());
    let mut body = first;
    if lines.get(body).is_some_and(|l| is_wmo_heading(l)) {
        body += 1;
        if lines.get(body).is_some_and(|l| is_awips_id(l)) {
            body += 1;
        }
    }
    lines.drain(..body);

    let mut issued = None;
    let mut kept = Vec::new();
    for line in lines {
        if issued.is_none()
            && let Some(rest) = strip_prefix_ignore_case(line.trim(), "Message Date:")
        {
            issued = parse_message_date(rest);
            if issued.is_some() {
                continue;
            }
        }
        let cleaned = strip_noise(line);
        let trimmed = cleaned.trim();
        if trimmed == "$$" || (!trimmed.is_empty() && trimmed.chars().all(|c| c == '*' || c == '$')) {
            continue;
        }
        kept.push(cleaned.trim_end().to_owned());
    }

    // Blank lines: none at either end, at most one in a row.
    let mut out: Vec<String> = Vec::new();
    for line in kept {
        if line.is_empty() && out.last().is_none_or(|l: &String| l.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    if out.is_empty() {
        return Err(StatusError::EmptyText);
    }
    // The file cannot be older than its message, and a message written long
    // before its file was sent (or one in the future) has its date wrong:
    // local time written as UTC, or a typo. The listing time is then the
    // better guess.
    let issued = issued.filter(|t| {
        *t <= listed_at + chrono::Duration::minutes(MAX_DATE_AHEAD_MINUTES)
            && *t >= listed_at - chrono::Duration::minutes(MAX_DATE_BEHIND_MINUTES)
    });
    Ok(FreeText {
        site: site.trim().to_ascii_uppercase(),
        dated: issued.is_some(),
        issued: issued.unwrap_or(listed_at),
        text: out.join("\n"),
    })
}

/// `NOUS62 KTBW 051205` (with an optional `BBB` group).
fn is_wmo_heading(line: &str) -> bool {
    let fields: Vec<&str> = line.split_whitespace().collect();
    matches!(fields.len(), 3 | 4)
        && fields[0].len() == 6
        && fields[0].bytes().all(|b| b.is_ascii_alphanumeric())
        && fields[1].len() == 4
        && fields[2].len() == 6
        && fields[2].bytes().all(|b| b.is_ascii_digit())
}

/// `FTMTBW`: one word of letters and digits.
fn is_awips_id(line: &str) -> bool {
    let line = line.trim();
    (4..=9).contains(&line.len()) && line.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

/// A `Message Date:` value, in UTC unless it names a US time zone: as
/// most offices write it, `Nov 05 2026 12:05:16`; and as others do,
/// `SEP 25 2026 0040 UTC`, `SEP 24 2026 13:38Z`, `NOVEMBER 26 2026 1131Z`,
/// `THU NOV 6 2026 0007 UTC`, `TUE DEC 1 2026 7:54 AM EST`.
fn parse_message_date(text: &str) -> Option<DateTime<Utc>> {
    const WEEKDAYS: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
    let mut words: Vec<String> = text.split_whitespace().map(|w| w.trim_end_matches(',').to_ascii_uppercase()).collect();
    if words.first().is_some_and(|w| WEEKDAYS.iter().any(|d| w.starts_with(d))) {
        words.remove(0);
    }
    // The zone, as hours east of UTC.
    let mut offset = 0;
    if let Some(zone) = words.last().and_then(|w| zone_offset(w)) {
        offset = zone;
        words.pop();
    }
    let mut pm = None;
    if let Some(w) = words.last().filter(|w| *w == "AM" || *w == "PM") {
        pm = Some(w == "PM");
        words.pop();
    }
    let [month, day, year, time] = &words[..] else { return None };
    let time = time.strip_suffix('Z').unwrap_or(time);
    let month = month_number(month)?;
    let (day, year): (u32, i32) = (day.parse().ok()?, year.parse().ok()?);
    let fields: Vec<&str> = time.split(':').collect();
    let (mut hour, minute, second): (u32, u32, u32) = match fields[..] {
        [h, m, s] => (h.parse().ok()?, m.parse().ok()?, s.parse().ok()?),
        [h, m] => (h.parse().ok()?, m.parse().ok()?, 0),
        [hm] if hm.len() == 4 => (hm[..2].parse().ok()?, hm[2..].parse().ok()?, 0),
        _ => return None,
    };
    match pm {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(true) if hour != 12 => hour += 12,
        Some(false) if hour == 12 => hour = 0,
        _ => {}
    }
    let local = chrono::NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, minute, second)?;
    Some(Utc.from_utc_datetime(&local) - chrono::Duration::hours(offset))
}

/// `NOV`, `Nov`, `NOVEMBER` → 11.
fn month_number(word: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    const FULL: [&str; 12] = [
        "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER",
        "DECEMBER",
    ];
    let word = word.to_ascii_uppercase();
    let found = MONTHS.iter().position(|m| *m == word).or_else(|| FULL.iter().position(|m| *m == word))?;
    Some(found as u32 + 1)
}

/// Hours east of UTC for the zones notices are written in.
fn zone_offset(zone: &str) -> Option<i64> {
    Some(match zone {
        "UTC" | "GMT" | "Z" => 0,
        "AST" | "EDT" => -4,
        "EST" | "CDT" => -5,
        "CST" | "MDT" => -6,
        "MST" | "PDT" => -7,
        "PST" | "AKDT" => -8,
        "AKST" | "HDT" => -9,
        "HST" => -10,
        "CHST" => 10,
        _ => return None,
    })
}

/// The line with runs of three or more `*` removed.
fn strip_noise(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut stars = 0;
    for c in line.chars().chain(std::iter::once('\0')) {
        if c == '*' {
            stars += 1;
            continue;
        }
        if (1..3).contains(&stars) {
            out.extend(std::iter::repeat_n('*', stars));
        }
        stars = 0;
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

// -- General Status Message ---------------------------------------------------

/// Message code of a GSM (Message Header HW1).
pub const GSM_MESSAGE_CODE: i16 = 2;
/// Bytes following the GSM block's length field (HW11).
pub const GSM_BLOCK_LENGTH: u16 = 178;
/// Bytes from the Message Header to the end of the GSM block: 9 header
/// halfwords, the divider and the length, then 178 bytes.
const GSM_MESSAGE_BYTES: usize = 22 + GSM_BLOCK_LENGTH as usize;
/// How far into a file the Message Header is looked for.
const MAX_PREAMBLE_BYTES: usize = 256;

/// Whether ICD bit `n` (bit 15 the least significant) is set in `raw`.
fn bit(raw: u16, n: u8) -> bool {
    raw & (1 << (15 - n)) != 0
}

/// HW12: the scan mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    ClearAir,
    Precipitation,
    /// 0, or a value the ICD does not define.
    Unknown(u16),
}

impl Mode {
    fn from_raw(raw: u16) -> Self {
        match raw {
            1 => Mode::ClearAir,
            2 => Mode::Precipitation,
            other => Mode::Unknown(other),
        }
    }

    /// `Precip mode`, `Clear air mode`.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Mode::ClearAir => Some("Clear air mode"),
            Mode::Precipitation => Some("Precip mode"),
            Mode::Unknown(_) => None,
        }
    }
}

/// An operating state: the RDA's (HW36) or the RPG's (HW41).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Startup,
    Standby,
    Restart,
    Operate,
    /// No bits set: the RPG cannot tell.
    Indeterminate,
}

impl State {
    /// `operate`, `standby`: as the DTOs spell it.
    pub fn name(self) -> &'static str {
        match self {
            State::Startup => "startup",
            State::Standby => "standby",
            State::Restart => "restart",
            State::Operate => "operate",
            State::Indeterminate => "indeterminate",
        }
    }
}

/// HW36, RDA Status. Bit 14 startup, 13 standby, 12 restart, 11 operate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RdaStatus(pub u16);

impl RdaStatus {
    pub fn state(self) -> State {
        if bit(self.0, 11) {
            State::Operate
        } else if bit(self.0, 13) {
            State::Standby
        } else if bit(self.0, 12) {
            State::Restart
        } else if bit(self.0, 14) {
            State::Startup
        } else {
            State::Indeterminate
        }
    }
}

/// HW41, RPG Status. Bit 15 restart, 14 operate, 13 standby.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RpgStatus(pub u16);

impl RpgStatus {
    pub fn state(self) -> State {
        if bit(self.0, 14) {
            State::Operate
        } else if bit(self.0, 13) {
            State::Standby
        } else if bit(self.0, 15) {
            State::Restart
        } else {
            State::Indeterminate
        }
    }
}

/// HW13, RDA Operability Status. Bit 14 online, 13 maintenance action
/// required, 12 maintenance action mandatory, 11 commanded shutdown,
/// 10 inoperable, 8 wideband disconnect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operability(pub u16);

impl Operability {
    pub fn online(self) -> bool {
        bit(self.0, 14)
    }
    pub fn maintenance_required(self) -> bool {
        bit(self.0, 13)
    }
    pub fn maintenance_mandatory(self) -> bool {
        bit(self.0, 12)
    }
    pub fn commanded_shutdown(self) -> bool {
        bit(self.0, 11)
    }
    pub fn inoperable(self) -> bool {
        bit(self.0, 10)
    }
    pub fn wideband_disconnect(self) -> bool {
        bit(self.0, 8)
    }

    /// The most serious condition: `inoperable`, `commanded shutdown`,
    /// `wideband disconnect`, `maintenance mandatory`, `maintenance
    /// required`, `online`, or `indeterminate` with no bits set.
    pub fn name(self) -> &'static str {
        if self.inoperable() {
            "inoperable"
        } else if self.commanded_shutdown() {
            "commanded shutdown"
        } else if self.wideband_disconnect() {
            "wideband disconnect"
        } else if self.maintenance_mandatory() {
            "maintenance mandatory"
        } else if self.maintenance_required() {
            "maintenance required"
        } else if self.online() {
            "online"
        } else {
            "indeterminate"
        }
    }
}

/// HW39, RPG Operability Status. Bit 15 loadshed, 14 online, 13
/// maintenance action required, 12 maintenance action mandatory,
/// 11 commanded shutdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RpgOperability(pub u16);

impl RpgOperability {
    pub fn loadshed(self) -> bool {
        bit(self.0, 15)
    }
    pub fn online(self) -> bool {
        bit(self.0, 14)
    }
    pub fn maintenance_required(self) -> bool {
        bit(self.0, 13)
    }
    pub fn maintenance_mandatory(self) -> bool {
        bit(self.0, 12)
    }
    pub fn commanded_shutdown(self) -> bool {
        bit(self.0, 11)
    }
}

/// HW38, Data Transmission Enabled. Bit 14 none, 13 reflectivity,
/// 12 velocity, 11 spectrum width, 10 dual-pol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moments(pub u16);

impl Moments {
    pub fn reflectivity(self) -> bool {
        bit(self.0, 13)
    }
    pub fn velocity(self) -> bool {
        bit(self.0, 12)
    }
    pub fn spectrum_width(self) -> bool {
        bit(self.0, 11)
    }
    pub fn dual_pol(self) -> bool {
        bit(self.0, 10)
    }
}

/// HW44, Product Availability. Bit 15 available, 14 degraded, 13 not
/// available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Degraded,
    NotAvailable,
    Unknown(u16),
}

impl Availability {
    fn from_raw(raw: u16) -> Self {
        if bit(raw, 13) {
            Availability::NotAvailable
        } else if bit(raw, 14) {
            Availability::Degraded
        } else if bit(raw, 15) {
            Availability::Available
        } else {
            Availability::Unknown(raw)
        }
    }

    /// `available`, `degraded`, `not available`, `unknown`.
    pub fn name(self) -> &'static str {
        match self {
            Availability::Available => "available",
            Availability::Degraded => "degraded",
            Availability::NotAvailable => "not available",
            Availability::Unknown(_) => "unknown",
        }
    }
}

/// HW58, VCP Supplemental Data. Bit 15 AVSET, 14 SAILS, 13 site-specific
/// VCP, 12 RxRN, 11 CBT, 10 VCP sequence, 9 SPRT, 8 MRLE, 7 base tilt,
/// 6 MPDA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VcpFlags(pub u16);

impl VcpFlags {
    pub fn avset(self) -> bool {
        bit(self.0, 15)
    }
    pub fn sails(self) -> bool {
        bit(self.0, 14)
    }
    pub fn site_specific(self) -> bool {
        bit(self.0, 13)
    }
    pub fn mrle(self) -> bool {
        bit(self.0, 8)
    }
    pub fn base_tilt(self) -> bool {
        bit(self.0, 7)
    }
}

/// A decoded General Status Message.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneralStatus {
    /// When the RPG sent it (Message Header HW2–4).
    pub issued: DateTime<Utc>,
    /// HW12.
    pub mode: Mode,
    /// HW14.
    pub vcp: u16,
    /// HW16–35 and HW53–57, as many as HW15 counts.
    pub elevations_deg: Vec<f32>,
    pub rda_status: RdaStatus,
    pub rda_operability: Operability,
    /// HW37: the RDA alarm bits; 0 is no alarms.
    pub rda_alarms: u16,
    pub data_enabled: Moments,
    pub rpg_status: RpgStatus,
    pub rpg_operability: RpgOperability,
    /// HW40: the RPG alarm bits.
    pub rpg_alarms: u16,
    /// HW44, raw.
    pub product_availability_raw: u16,
    pub vcp_flags: VcpFlags,
    /// HW48: the RDA build (`24.2`); `None` for 0, a legacy RDA.
    pub rda_build: Option<f32>,
}

impl GeneralStatus {
    pub fn rda_state(&self) -> State {
        self.rda_status.state()
    }

    pub fn rpg_state(&self) -> State {
        self.rpg_status.state()
    }

    pub fn product_availability(&self) -> Availability {
        Availability::from_raw(self.product_availability_raw)
    }

    pub fn sails(&self) -> bool {
        self.vcp_flags.sails()
    }

    pub fn avset(&self) -> bool {
        self.vcp_flags.avset()
    }

    /// Whether the radar is down or not running: not in operate (standby,
    /// startup, restart), inoperable or in commanded shutdown, or its
    /// products are not available. An indeterminate state is not news.
    pub fn is_outage(&self) -> bool {
        self.outage_words().is_some()
    }

    fn outage_words(&self) -> Option<&'static str> {
        let op = self.rda_operability;
        if op.inoperable() {
            return Some("inoperable");
        }
        if op.commanded_shutdown() {
            return Some("shut down");
        }
        match self.rda_state() {
            State::Standby => return Some("in standby"),
            State::Startup => return Some("starting up"),
            State::Restart => return Some("restarting"),
            State::Operate | State::Indeterminate => {}
        }
        if self.product_availability() == Availability::NotAvailable {
            return Some("products not available");
        }
        None
    }

    /// One line for the status line when the radar is not operating:
    /// `KTBW radar in standby (status 19:00Z)`; `None` when it is (operate
    /// and online say nothing).
    pub fn headline(&self, site: &str) -> Option<String> {
        let words = self.outage_words()?;
        Some(format!("{} radar {words} (status {})", site.trim().to_ascii_uppercase(), self.issued.format("%H:%MZ")))
    }

    /// The tooltip's line: `Precip mode · VCP 215`.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(mode) = self.mode.label() {
            parts.push(mode.to_owned());
        }
        if self.vcp > 0 {
            parts.push(format!("VCP {}", self.vcp));
        }
        parts.join(" · ")
    }
}

/// Decodes a GSM file: its WMO heading and AWIPS id, if any, then the
/// Message Header with code 2, the `-1` divider and a 178-byte block.
pub fn parse_gsm(bytes: &[u8]) -> Result<GeneralStatus, StatusError> {
    let start = find_gsm_start(bytes)?;
    let m = &bytes[start..];
    if m.len() < GSM_MESSAGE_BYTES {
        return Err(StatusError::Truncated { needed: GSM_MESSAGE_BYTES, available: m.len() });
    }
    // Halfword `n` of the message, counted from 1 as the ICD does.
    let hw = |n: usize| u16::from_be_bytes([m[2 * (n - 1)], m[2 * (n - 1) + 1]]);
    let date = hw(2);
    let time = (u32::from(hw(3)) << 16) | u32::from(hw(4));
    let issued = nexrad_datetime(date, time).unwrap_or(DateTime::UNIX_EPOCH);
    let cuts = usize::from(hw(15)).min(25);
    let elevation_hw = |i: usize| if i < 20 { 16 + i } else { 53 + (i - 20) };
    let elevations_deg = (0..cuts).map(|i| f32::from(hw(elevation_hw(i)) as i16) / 10.0).collect();
    let build = hw(48);
    Ok(GeneralStatus {
        issued,
        mode: Mode::from_raw(hw(12)),
        vcp: hw(14),
        elevations_deg,
        rda_status: RdaStatus(hw(36)),
        rda_operability: Operability(hw(13)),
        rda_alarms: hw(37),
        data_enabled: Moments(hw(38)),
        rpg_operability: RpgOperability(hw(39)),
        rpg_alarms: hw(40),
        rpg_status: RpgStatus(hw(41)),
        product_availability_raw: hw(44),
        rda_build: (build > 0).then(|| f32::from(build) / 10.0),
        vcp_flags: VcpFlags(hw(58)),
    })
}

/// The offset of the GSM's Message Header: code 2 at HW1, `-1` at HW10 and
/// 178 at HW11.
fn find_gsm_start(bytes: &[u8]) -> Result<usize, StatusError> {
    let searched = bytes.len().saturating_sub(22).min(MAX_PREAMBLE_BYTES);
    if bytes.len() < 22 {
        return Err(StatusError::NoGsmHeader { searched: 0 });
    }
    (0..=searched)
        .find(|&p| {
            let m = &bytes[p..];
            m.len() >= 22
                && m[0..2] == GSM_MESSAGE_CODE.to_be_bytes()
                && m[18..20] == [0xFF, 0xFF]
                && m[20..22] == GSM_BLOCK_LENGTH.to_be_bytes()
        })
        .ok_or(StatusError::NoGsmHeader { searched })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_count_from_the_most_significant() {
        assert!(bit(0x0002, 14));
        assert!(bit(0x8000, 0));
        assert!(bit(0x0001, 15));
        assert!(!bit(0x0002, 15));
    }

    #[test]
    fn message_dates_in_every_spelling_seen() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        assert_eq!(parse_message_date("Nov 05 2026 12:05:16"), Some(at("2026-11-05T12:05:16Z")));
        assert_eq!(parse_message_date("DEC 01 2026 13:55:17"), Some(at("2026-12-01T13:55:17Z")));
        assert_eq!(parse_message_date("SEP 25 2026 0040 UTC"), Some(at("2026-09-25T00:40:00Z")));
        assert_eq!(parse_message_date("SEP 24 2026 13:38Z"), Some(at("2026-09-24T13:38:00Z")));
        assert_eq!(parse_message_date("Dec 1 2026 13:55"), Some(at("2026-12-01T13:55:00Z")));
        assert_eq!(parse_message_date("NOVEMBER 26 2026 1131Z"), Some(at("2026-11-26T11:31:00Z")));
        assert_eq!(parse_message_date("NOVEMBER 22 2026 20:12 UTC"), Some(at("2026-11-22T20:12:00Z")));
        assert_eq!(parse_message_date("THU NOV 6 2026 0007 UTC"), Some(at("2026-11-06T00:07:00Z")));
        assert_eq!(parse_message_date("TUE DEC 1 2026 7:54 AM EST"), Some(at("2026-12-01T12:54:00Z")));
        assert_eq!(parse_message_date("THU NOV 12 2026 9:47 PM EST"), Some(at("2026-11-13T02:47:00Z")));
        assert_eq!(parse_message_date("Nov 12 2026 12:05 AM CST"), Some(at("2026-11-12T06:05:00Z")));
        assert_eq!(parse_message_date("Nov 12 2026 13:05 PM"), None);
        assert_eq!(parse_message_date("tomorrow"), None);
        assert_eq!(parse_message_date(""), None);
        assert_eq!(strip_prefix_ignore_case("MESSAGE DATE: x", "Message Date:"), Some(" x"));
    }

    #[test]
    fn noise_runs_go_and_short_stars_stay() {
        assert_eq!(strip_noise("***** NOTICE *****"), " NOTICE ");
        assert_eq!(strip_noise("a ** b * c"), "a ** b * c");
    }
}
