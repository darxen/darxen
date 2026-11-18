//! Message Header Block: halfwords 1–9, 18 bytes, big-endian.

use binrw::BinRead;
use chrono::{DateTime, Utc};

/// Size of the Message Header Block in bytes.
pub const MESSAGE_HEADER_LEN: usize = 18;

const SECONDS_PER_DAY: i64 = 86_400;

/// The 18-byte Message Header (ICD 2620001, Figure 3-3).
#[derive(BinRead, Debug, Clone, Copy, PartialEq, Eq)]
#[br(big)]
pub struct MessageHeader {
    /// HW1: message code; equals the product code for product messages.
    pub message_code: i16,
    /// HW2: modified Julian date (days since 1970-01-01, where 1 = 1970-01-01).
    pub date: u16,
    /// HW3–4: seconds after midnight UTC.
    pub time: u32,
    /// HW5–6: message length in bytes (of the *compressed* product, if compressed).
    pub length: u32,
    /// HW7: source ID.
    pub source_id: u16,
    /// HW8: destination ID.
    pub destination_id: u16,
    /// HW9: number of blocks (header + PDB + data blocks).
    pub block_count: u16,
}

impl MessageHeader {
    /// Time of message transmission.
    pub fn timestamp(&self) -> Option<DateTime<Utc>> {
        nexrad_datetime(self.date, self.time)
    }
}

/// Converts a NEXRAD (modified Julian date, seconds after midnight) pair to UTC.
///
/// The ICD defines the date as days since 1 January 1970 **where 1 = 1 January 1970**,
/// so the Unix day number is `date - 1`. Returns `None` for date 0 or out-of-range values.
pub fn nexrad_datetime(date: u16, seconds_after_midnight: u32) -> Option<DateTime<Utc>> {
    if date == 0 {
        return None;
    }
    let unix = (i64::from(date) - 1) * SECONDS_PER_DAY + i64::from(seconds_after_midnight);
    DateTime::from_timestamp(unix, 0)
}
