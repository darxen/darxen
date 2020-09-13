use chrono::{DateTime, Utc};
use thiserror::Error;

mod parse;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error("todo")]
    UnexpectedEof,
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
    scale_factor: ScaledInteger,
    num_radials: u16,
    rle_halfwords_per_radial: u16,
    // [0.0, 359.9]
    radial_start_angle: ScaledInteger,
    // 0.0 to 2.0
    radial_angle_delta: ScaledInteger,
    // TODO
    //radials: todo,
}

type ScaledInteger = u16;
