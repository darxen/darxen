use thiserror::Error;

/// Every way decoding a NEXRAD Level III product can fail.
#[derive(Debug, Error)]
pub enum ParseError {
    /// No byte offset in the preamble search window looked like a Message Header.
    #[error("no NEXRAD Message Header found within the first {searched} bytes")]
    NoMessageHeader { searched: usize },

    /// A read ran past the end of the available data.
    #[error("truncated input: needed {needed} bytes at offset {offset}, {available} available")]
    Truncated {
        offset: usize,
        needed: usize,
        available: usize,
    },

    /// A `-1` (0xFFFF) block or layer divider was expected but not found.
    #[error("expected 0xFFFF divider at offset {offset}, found {found:#06x}")]
    BadDivider { offset: usize, found: u16 },

    /// The Product Symbology Block did not carry block ID 1.
    #[error("expected symbology block id 1, found {0}")]
    BadBlockId(u16),

    /// A storm track (packet 23/24) holding a packet this crate can't read.
    #[error("unknown packet {code:#06x} inside a track at offset {offset}")]
    UnknownPacket { code: u16, offset: usize },

    /// A Tabular or Graphic Alphanumeric Block with the wrong block ID.
    #[error("expected alphanumeric block id {expected}, found {found}")]
    BadAlphanumericBlock { expected: u16, found: u16 },

    /// A raster packet row whose runs don't add up to the first row's width.
    #[error("raster row {row} is {found} cells wide, expected {expected}")]
    RasterRowWidth { row: usize, expected: usize, found: usize },

    /// HW51 announced bzip2, but the payload is neither a bzip2 stream nor an uncompressed block.
    #[error("HW51 declares bzip2 compression but the payload has no 'BZh' signature")]
    CompressionMismatch,

    /// HW51 holds a compression method this crate does not implement.
    #[error("unsupported compression method {0} in PDB halfword 51")]
    UnsupportedCompression(u16),

    /// The bzip2 stream was corrupt.
    #[error("bzip2 decompression failed: {0}")]
    Bzip2(#[source] std::io::Error),

    /// The decompressed payload exceeded [`super::compression::MAX_DECOMPRESSED_BYTES`].
    #[error("decompressed payload exceeds {limit} bytes")]
    DecompressionLimit { limit: usize },

    /// A fixed-layout header failed to decode.
    #[error("header decode failed: {0}")]
    Header(#[from] binrw::Error),
}
