use chrono::{DateTime, Utc};
use thiserror::Error;

mod parse;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error("todo")]
    UnexpectedEof,

    #[error("todo")]
    FieldOutOfRange,

    #[error("{0:?}")]
    OfKind(nom::error::ErrorKind),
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
    first_range_bin: u16,
    range_bins_per_radial: u16,
    center_i: i16,
    center_j: i16,
    // .001 to 8.000
    scale_factor: ScaledInteger3,
    num_radials: u16,
    rle_halfwords_per_radial: u16,
    // [0.0, 359.9]
    radial_start_angle: ScaledInteger1,
    // 0.0 to 2.0
    radial_angle_delta: ScaledInteger1,
    // TODO
    //radials: todo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RadialData {
    radial_len: usize,
    radials: Vec<u8>,
}

impl RadialData {
    pub fn radial(&self, n: usize) -> &[u8] {
        let start = self.radial_len * n;
        &self.radials[start..start + self.radial_len]
    }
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
