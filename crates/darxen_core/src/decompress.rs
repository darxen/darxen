//! Decompression middleware.
//!
//! Per the ICD, everything after the Product Description Block is compressed
//! when PDB HW51 is 1, and block offsets in the PDB refer to the *uncompressed*
//! layout. [`materialize_payload`] therefore rebuilds a logical message
//! (`Message Header ‖ PDB ‖ decompressed payload`) so offsets resolve the same
//! way for compressed and uncompressed products.

use std::{borrow::Cow, io::Read};

use byteorder::{BigEndian, ByteOrder};

use crate::{error::ParseError, PAYLOAD_OFFSET};

/// Upper bound on decompressed payload size, as a guard against decompression bombs.
pub const MAX_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Byte offset of HW51 (compression method) from message start.
pub const HW51_OFFSET: usize = 100;
/// Byte offset of HW52–53 (uncompressed size) from message start.
const HW52_OFFSET: usize = 102;

const BZIP2_MAGIC: &[u8; 3] = b"BZh";
const BLOCK_DIVIDER: [u8; 2] = [0xFF, 0xFF];

/// Payload compression as determined from HW51 and the payload signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compression {
    None,
    Bzip2,
}

/// Determines how the payload following the PDB is encoded.
///
/// `message` must start at the Message Header. HW51 drives the decision, and the
/// payload signature confirms it, because HW51 is a product-dependent parameter
/// that only means "compression" on products the ICD lists as compressible:
///
/// | HW51 | payload starts with | result |
/// |------|---------------------|--------|
/// | 1    | `BZh`               | `Bzip2` |
/// | 1    | `0xFFFF` divider    | `None` (flag present, data uncompressed) |
/// | 1    | anything else       | `Err(CompressionMismatch)` |
/// | ≠1   | `BZh`               | `Bzip2` (signature is unambiguous: an uncompressed payload starts with a divider) |
/// | ≠1   | anything else       | `None` |
pub fn detect_compression(message: &[u8]) -> Result<Compression, ParseError> {
    let hw51 = read_u16(message, HW51_OFFSET)?;
    let payload = message.get(PAYLOAD_OFFSET..).unwrap_or(&[]);
    let has_bzip2_magic = payload.starts_with(BZIP2_MAGIC);
    let has_divider = payload.starts_with(&BLOCK_DIVIDER);

    match (hw51, has_bzip2_magic) {
        (_, true) => Ok(Compression::Bzip2),
        (1, false) if has_divider || payload.is_empty() => Ok(Compression::None),
        (1, false) => Err(ParseError::CompressionMismatch),
        (_, false) => Ok(Compression::None),
    }
}

/// Returns the logical (uncompressed) message.
///
/// `bytes` must start at the Message Header (see [`crate::wmo::frame`]).
/// Uncompressed products are returned borrowed with no copy; compressed products
/// are returned as `Message Header ‖ PDB ‖ decompressed payload`.
pub fn materialize_payload<'a>(bytes: &'a [u8]) -> Result<Cow<'a, [u8]>, ParseError> {
    match detect_compression(bytes)? {
        Compression::None => Ok(Cow::Borrowed(bytes)),
        Compression::Bzip2 => {
            let (head, body) = bytes.split_at(PAYLOAD_OFFSET);
            let declared = read_u32(bytes, HW52_OFFSET)? as usize;
            let capacity = PAYLOAD_OFFSET + declared.min(MAX_DECOMPRESSED_BYTES);

            let mut logical = Vec::with_capacity(capacity);
            logical.extend_from_slice(head);
            bzip2::read::MultiBzDecoder::new(body)
                .take(MAX_DECOMPRESSED_BYTES as u64 + 1)
                .read_to_end(&mut logical)
                .map_err(ParseError::Bzip2)?;

            if logical.len() - PAYLOAD_OFFSET > MAX_DECOMPRESSED_BYTES {
                return Err(ParseError::DecompressionLimit {
                    limit: MAX_DECOMPRESSED_BYTES,
                });
            }
            Ok(Cow::Owned(logical))
        }
    }
}

fn read_u16(buf: &[u8], offset: usize) -> Result<u16, ParseError> {
    slice(buf, offset, 2).map(BigEndian::read_u16)
}

fn read_u32(buf: &[u8], offset: usize) -> Result<u32, ParseError> {
    slice(buf, offset, 4).map(BigEndian::read_u32)
}

fn slice(buf: &[u8], offset: usize, len: usize) -> Result<&[u8], ParseError> {
    buf.get(offset..offset + len).ok_or(ParseError::Truncated {
        offset,
        needed: len,
        available: buf.len().saturating_sub(offset),
    })
}
