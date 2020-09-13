use chrono::{DateTime, Utc};
use smallvec::SmallVec;
use thiserror::Error;

mod parse;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error("todo")]
    UnexpectedEof,

    #[error("todo")]
    FieldOutOfRange,

    #[error("todo")]
    TooManyRangeBins,

    #[error("todo")]
    TooFewRangeBins,

    #[error("{kind:?}")]
    OfKind {
        kind: nom::error::ErrorKind,
        #[source]
        inner: Option<Box<Error>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct NexradMessage {
    wmo_header: WmoHeader,

    msg: MessageHeader,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WmoHeader {
    raw: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageHeader {
    code: MessageCode,
    when: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MessageCode {
    Raw(i16),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadialDataPacket {
    center_i: i16,
    center_j: i16,
    // .001 to 8.000
    scale_factor: ScaledInteger3,
    //num_radials: u16,
    //rle_halfwords_per_radial: u16,
    radials: Radials,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Radials {
    first_range_bin: u16,
    range_bins_per_radial: u16,
    range_bins: Vec<u8>,
    radials: Vec<Radial>,
}

//impl RadialData {
//    pub fn radial(&self, n: usize) -> &[u8] {
//        let start = self.radial_len * n;
//        &self.radials[start..start + self.radial_len]
//    }
//}

#[derive(Debug, Clone, PartialEq)]
pub struct Radial {
    // [0.0, 359.9]
    start_angle: ScaledInteger1,
    // 0.0 to 2.0
    angle_delta: ScaledInteger1,
    start: usize,
    //ranges: SmallVec<[u8; 256]>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScaledInteger1(u16);
impl ScaledInteger1 {
    pub fn as_f32(self) -> f32 {
        self.0 as f32 / 10.0
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScaledInteger3(u16);
impl ScaledInteger3 {
    pub fn as_f32(self) -> f32 {
        self.0 as f32 / 1000.0
    }
}
