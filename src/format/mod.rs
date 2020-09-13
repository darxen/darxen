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
    n: u16,
}
