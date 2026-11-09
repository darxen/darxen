//! Framing: locating the binary NEXRAD message behind a variable ASCII preamble.
//!
//! A Level III file usually begins with a WMO abbreviated heading and an AWIPS
//! product identifier, each terminated by `CR CR LF`:
//!
//! ```text
//! SDUS62 KTBW 181848\r\r\n      <- T1T2A1A2ii CCCC YYGGgg [BBB]
//! N0QTBW\r\r\n                  <- AWIPS ID (NNN + XXX)
//! <18-byte Message Header> ...
//! ```
//!
//! That preamble is *not* a fixed 27 bytes: the sample above is 30, NOAAPort/LDM
//! feeds prepend an `SOH CR CR LF nnn CR CR LF` sequence line, corrected products
//! append a `BBB` group, and some archives strip the preamble entirely. The
//! scanner therefore anchors on binary structure instead of ASCII length.

use crate::{error::ParseError, PAYLOAD_OFFSET};

/// Maximum number of preamble bytes searched for the Message Header.
pub const MAX_PREAMBLE_BYTES: usize = 256;

/// Byte offset of the PDB block divider (HW10) from the message start.
const PDB_DIVIDER_OFFSET: usize = 18;
/// Byte offset of the PDB product code (HW16) from the message start.
const PDB_PRODUCT_CODE_OFFSET: usize = 30;

/// Parsed WMO heading and AWIPS identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoHeader {
    /// Data type designator and bulletin number, e.g. `SDUS62`.
    pub ttaaii: String,
    /// Originating ICAO station, e.g. `KTBW`.
    pub cccc: String,
    /// Day of month, hour and minute (UTC), e.g. `181848`.
    pub yygggg: String,
    /// Optional amendment / correction indicator, e.g. `CCA`.
    pub bbb: Option<String>,
    /// AWIPS product identifier, e.g. `N0QTBW`.
    pub awips_id: Option<String>,
}

/// A raw product split into its ASCII preamble and binary message.
#[derive(Debug, Clone, Copy)]
pub struct Framed<'a> {
    /// The bytes preceding the Message Header (possibly empty).
    pub preamble: &'a [u8],
    /// The binary message, starting at Message Header halfword 1.
    pub message: &'a [u8],
}

impl Framed<'_> {
    /// Leniently parses the preamble. Returns `None` if it holds no recognizable heading.
    pub fn wmo_header(&self) -> Option<WmoHeader> {
        WmoHeader::parse(self.preamble)
    }
}

/// Finds the byte offset of the 18-byte Message Header.
///
/// A candidate offset `p` is accepted when the bytes at `p` look like a
/// Message Header followed by a Product Description Block:
/// * the PDB divider (HW10) at `p + 18` is `0xFFFF`, and
/// * the message code (HW1) equals the PDB product code (HW16).
pub fn find_message_start(buf: &[u8]) -> Result<usize, ParseError> {
    let last_candidate = buf.len().saturating_sub(PAYLOAD_OFFSET);
    let searched = last_candidate.min(MAX_PREAMBLE_BYTES);
    (0..=searched)
        .find(|&p| is_message_start(&buf[p..]))
        .ok_or(ParseError::NoMessageHeader { searched })
}

/// Splits a raw product into preamble and binary message.
pub fn frame(buf: &[u8]) -> Result<Framed<'_>, ParseError> {
    let start = find_message_start(buf)?;
    let (preamble, message) = buf.split_at(start);
    Ok(Framed { preamble, message })
}

fn is_message_start(m: &[u8]) -> bool {
    m.len() >= PAYLOAD_OFFSET
        && m[PDB_DIVIDER_OFFSET..PDB_DIVIDER_OFFSET + 2] == [0xFF, 0xFF]
        && m[0..2] == m[PDB_PRODUCT_CODE_OFFSET..PDB_PRODUCT_CODE_OFFSET + 2]
}

impl WmoHeader {
    /// Parses the heading line and the AWIPS line that follows it.
    ///
    /// Control characters (SOH, CR) and NOAAPort sequence-number lines are skipped.
    pub fn parse(preamble: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(preamble).ok()?;
        let mut lines = text
            .split('\n')
            .map(|line| line.trim_matches(|c: char| c.is_control() || c.is_whitespace()))
            .filter(|line| !line.is_empty());

        let heading = lines
            .by_ref()
            .find(|line| line.split_whitespace().count() >= 3)?;
        let mut fields = heading.split_whitespace();
        let ttaaii = fields.next()?.to_owned();
        let cccc = fields.next()?.to_owned();
        let yygggg = fields.next()?.to_owned();
        let bbb = fields.next().map(str::to_owned);
        let awips_id = lines.next().map(str::to_owned);

        Some(Self {
            ttaaii,
            cccc,
            yygggg,
            bbb,
            awips_id,
        })
    }
}
