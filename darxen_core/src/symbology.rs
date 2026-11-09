//! Product Symbology Block and radial display-data packets.
//!
//! Two radial packet formats are decoded:
//!
//! * **Packet code `0xAF1F`**: Radial Data Packet, 16 data levels (ICD Figure 3-10).
//!   Each radial is run-length encoded: every byte is `run << 4 | level`.
//! * **Packet code `16` (`0x0010`)**: Digital Radial Data Array Packet, 256 data
//!   levels (ICD Figure 3-11c). One byte per range bin, radials halfword-padded.
//!   Used by digital products such as 94/99 and super-resolution 153/154.
//!
//! Any other packet code ends decoding of its *layer*: several packet types
//! (`0xAF1F`, raster `0xBA0F`/`0xBA07`) carry no length field, so the enclosing
//! layer is the only boundary that can be skipped safely. Skipped codes are
//! reported in [`Symbology::skipped_packets`] instead of failing the parse.

use byteorder::{BigEndian, ByteOrder};
use smallvec::SmallVec;

use crate::error::ParseError;

/// Packet code of the 16-level RLE radial packet.
pub const PACKET_RADIAL_RLE: u16 = 0xAF1F;
/// Packet code of the 256-level digital radial data array packet.
pub const PACKET_DIGITAL_RADIAL: u16 = 0x0010;

const SYMBOLOGY_BLOCK_ID: u16 = 1;
const DIVIDER: u16 = 0xFFFF;
const ANGLE_SCALE: f32 = 0.1;
const SCALE_FACTOR_SCALE: f32 = 0.001;

/// How a [`RadialData`] packet encoded its levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RadialEncoding {
    /// Packet `0xAF1F`: 4-bit levels (0–15), run-length encoded.
    Rle16Level,
    /// Packet `16`: 8-bit levels (0–255), one byte per bin.
    Digital256Level,
}

impl RadialEncoding {
    /// The packet code this encoding is read from.
    pub fn packet_code(self) -> u16 {
        match self {
            Self::Rle16Level => PACKET_RADIAL_RLE,
            Self::Digital256Level => PACKET_DIGITAL_RADIAL,
        }
    }
}

/// One decoded radial packet.
///
/// Levels are stored row-major in one contiguous buffer
/// (`radial_count() × bin_count` bytes) so the data can be handed to a GPU
/// texture or across an FFI boundary without per-radial allocations.
#[derive(Debug, Clone, PartialEq)]
pub struct RadialData {
    /// Source packet format.
    pub encoding: RadialEncoding,
    /// Index of the first range bin.
    pub first_bin: u16,
    /// Number of range bins in every radial.
    pub bin_count: u16,
    /// I coordinate of the sweep centre (km/4).
    pub i_center: i16,
    /// J coordinate of the sweep centre (km/4).
    pub j_center: i16,
    /// Raw scale factor ×1000. Packet `0xAF1F`: pixels per range bin.
    /// Packet 16: cosine of the elevation angle.
    pub scale_factor_raw: u16,
    /// Radial start angles in degrees clockwise from north.
    pub start_angles_deg: Vec<f32>,
    /// Radial widths in degrees.
    pub delta_angles_deg: Vec<f32>,
    /// Unpacked levels, `bin_count` bytes per radial. Level 0 = below threshold.
    pub levels: Vec<u8>,
}

/// Borrowed view of a single radial.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radial<'a> {
    /// Start angle in degrees clockwise from north.
    pub start_angle_deg: f32,
    /// Radial width in degrees.
    pub delta_angle_deg: f32,
    /// One level per range bin.
    pub bins: &'a [u8],
}

impl RadialData {
    /// Number of radials.
    pub fn radial_count(&self) -> usize {
        self.start_angles_deg.len()
    }

    /// Scale factor as a float (raw ÷ 1000).
    pub fn scale_factor(&self) -> f32 {
        f32::from(self.scale_factor_raw) * SCALE_FACTOR_SCALE
    }

    /// Returns radial `index`, or `None` if out of range.
    pub fn radial(&self, index: usize) -> Option<Radial<'_>> {
        let width = usize::from(self.bin_count);
        let start = index.checked_mul(width)?;
        Some(Radial {
            start_angle_deg: *self.start_angles_deg.get(index)?,
            delta_angle_deg: *self.delta_angles_deg.get(index)?,
            bins: self.levels.get(start..start + width)?,
        })
    }

    /// Iterates all radials in packet order.
    pub fn radials(&self) -> impl ExactSizeIterator<Item = Radial<'_>> + '_ {
        (0..self.radial_count()).map(|i| {
            self.radial(i)
                .expect("angles and levels are sized together during decode")
        })
    }
}

/// Decoded contents of the Product Symbology Block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Symbology {
    /// Number of data layers declared by the block.
    pub layer_count: u16,
    /// Radial packets, in file order.
    pub radials: Vec<RadialData>,
    /// Packet codes that were not decoded; each one ended decoding of its layer.
    pub skipped_packets: SmallVec<[u16; 4]>,
}

/// Decodes the Product Symbology Block.
///
/// `message` is the logical (decompressed) message starting at the Message
/// Header; `offset_halfwords` is PDB HW55–56.
pub fn decode_symbology(message: &[u8], offset_halfwords: u32) -> Result<Symbology, ParseError> {
    let offset = offset_halfwords as usize * 2;
    let mut block = Reader::at(message, offset)?;
    block.divider()?;
    let block_id = block.u16()?;
    if block_id != SYMBOLOGY_BLOCK_ID {
        return Err(ParseError::BadBlockId(block_id));
    }
    let _block_length = block.u32()?;
    let layer_count = block.u16()?;

    let mut symbology = Symbology {
        layer_count,
        ..Symbology::default()
    };

    for _ in 0..layer_count {
        block.divider()?;
        let layer_length = block.u32()? as usize;
        let mut layer = block.sub(layer_length)?;
        while !layer.is_empty() {
            match layer.u16()? {
                PACKET_RADIAL_RLE => symbology
                    .radials
                    .push(decode_radial_packet(&mut layer, RadialEncoding::Rle16Level)?),
                PACKET_DIGITAL_RADIAL => symbology
                    .radials
                    .push(decode_radial_packet(&mut layer, RadialEncoding::Digital256Level)?),
                unsupported => {
                    symbology.skipped_packets.push(unsupported);
                    break;
                }
            }
        }
    }
    Ok(symbology)
}

/// Decodes one radial packet. `r` is positioned just after the packet code.
pub fn decode_radial_packet(
    r: &mut Reader<'_>,
    encoding: RadialEncoding,
) -> Result<RadialData, ParseError> {
    let first_bin = r.u16()?;
    let bin_count = r.u16()?;
    let i_center = r.i16()?;
    let j_center = r.i16()?;
    let scale_factor_raw = r.u16()?;
    let radial_count = usize::from(r.u16()?);

    let width = usize::from(bin_count);
    let mut start_angles_deg = Vec::with_capacity(radial_count);
    let mut delta_angles_deg = Vec::with_capacity(radial_count);
    let mut levels = vec![0u8; radial_count * width];

    for index in 0..radial_count {
        // Packet 0xAF1F: count of RLE halfwords. Packet 16: count of data bytes.
        let count = usize::from(r.u16()?);
        start_angles_deg.push(f32::from(r.u16()?) * ANGLE_SCALE);
        delta_angles_deg.push(f32::from(r.u16()?) * ANGLE_SCALE);

        let row = &mut levels[index * width..(index + 1) * width];
        match encoding {
            RadialEncoding::Rle16Level => unpack_rle(r.bytes(count * 2)?, row),
            RadialEncoding::Digital256Level => {
                // Radials are halfword-aligned; an odd count is followed by one pad byte.
                let data = r.bytes(count + (count & 1))?;
                let n = count.min(width);
                row[..n].copy_from_slice(&data[..n]);
            }
        }
    }

    Ok(RadialData {
        encoding,
        first_bin,
        bin_count,
        i_center,
        j_center,
        scale_factor_raw,
        start_angles_deg,
        delta_angles_deg,
        levels,
    })
}

/// Expands `run << 4 | level` bytes into `out`. Runs past the end of `out` are
/// clipped; bins not covered by any run stay 0 (below threshold).
pub fn unpack_rle(rle: &[u8], out: &mut [u8]) {
    let mut pos = 0;
    for &byte in rle {
        let end = (pos + usize::from(byte >> 4)).min(out.len());
        out[pos..end].fill(byte & 0x0F);
        pos = end;
    }
}

/// Bounds-checked big-endian reader over a borrowed slice.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    buf: &'a [u8],
    /// Absolute offset of `buf[0]` within the message, for error reporting.
    base: usize,
}

impl<'a> Reader<'a> {
    /// Creates a reader over all of `buf`.
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, base: 0 }
    }

    /// Creates a reader starting at `offset` within `buf`.
    pub fn at(buf: &'a [u8], offset: usize) -> Result<Self, ParseError> {
        let rest = buf.get(offset..).ok_or(ParseError::Truncated {
            offset,
            needed: 0,
            available: 0,
        })?;
        Ok(Self {
            buf: rest,
            base: offset,
        })
    }

    /// Bytes remaining.
    pub fn remaining(&self) -> usize {
        self.buf.len()
    }

    /// True when no bytes remain.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Consumes and returns the next `n` bytes.
    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], ParseError> {
        if n > self.buf.len() {
            return Err(ParseError::Truncated {
                offset: self.base,
                needed: n,
                available: self.buf.len(),
            });
        }
        let (head, tail) = self.buf.split_at(n);
        self.buf = tail;
        self.base += n;
        Ok(head)
    }

    /// Consumes `n` bytes and returns a reader bounded to them.
    pub fn sub(&mut self, n: usize) -> Result<Reader<'a>, ParseError> {
        let base = self.base;
        Ok(Reader {
            buf: self.bytes(n)?,
            base,
        })
    }

    /// Reads a big-endian `u16`.
    pub fn u16(&mut self) -> Result<u16, ParseError> {
        self.bytes(2).map(BigEndian::read_u16)
    }

    /// Reads a big-endian `i16`.
    pub fn i16(&mut self) -> Result<i16, ParseError> {
        self.bytes(2).map(BigEndian::read_i16)
    }

    /// Reads a big-endian `u32`.
    pub fn u32(&mut self) -> Result<u32, ParseError> {
        self.bytes(4).map(BigEndian::read_u32)
    }

    /// Consumes a `-1` (0xFFFF) divider.
    pub fn divider(&mut self) -> Result<(), ParseError> {
        let offset = self.base;
        match self.u16()? {
            DIVIDER => Ok(()),
            found => Err(ParseError::BadDivider { offset, found }),
        }
    }
}
