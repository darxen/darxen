//! Product Symbology Block and radial display-data packets.
//!
//! Two radial packet formats and the raster packet are decoded:
//!
//! * **Packet code `0xAF1F`**: Radial Data Packet, 16 data levels (ICD Figure 3-10).
//!   Each radial is run-length encoded: every byte is `run << 4 | level`.
//! * **Packet code `16` (`0x0010`)**: Digital Radial Data Array Packet, 256 data
//!   levels (ICD Figure 3-11c). One byte per range bin, radials halfword-padded.
//!   Used by digital products such as 94/99 and super-resolution 153/154.
//! * **Packet codes `0xBA0F` / `0xBA07`**: Raster Data Packet, 16 data levels
//!   on a square grid of cells (ICD Figure 3-11). Each row is run-length
//!   encoded like `0xAF1F`. Used by composite reflectivity (37, 38), echo tops
//!   (41), VIL (57) and layer reflectivity (66, 67, 90).
//!
//! The graphic packets of the storm-cell products (text, symbols, vectors,
//! storm IDs, hail, mesocyclones, TVSs, tracks) are decoded by
//! [`super::graphic`] into [`Symbology::graphics`].
//!
//! Any other packet code ends decoding of its *layer*: several packet types
//! (`0xAF1F`, the raster packets) carry no length field, so an unknown
//! packet's end can't be found and the enclosing layer is the only boundary
//! that can be skipped safely. Skipped codes are reported in
//! [`Symbology::skipped_packets`] instead of failing the parse, as are the
//! graphic packets that are read past but not kept (wind barbs, cell trends).

use byteorder::{BigEndian, ByteOrder};
use smallvec::SmallVec;

use super::{
    graphic::{self, GraphicPacket},
    ParseError,
};

/// Packet code of the 16-level RLE radial packet.
pub const PACKET_RADIAL_RLE: u16 = 0xAF1F;
/// Packet code of the 256-level digital radial data array packet.
pub const PACKET_DIGITAL_RADIAL: u16 = 0x0010;
/// Packet codes of the 16-level raster data packet (the ICD gives both the
/// same layout; only `0xBA07` has been seen on tgftp).
pub const PACKET_RASTER: [u16; 2] = [0xBA0F, 0xBA07];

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

/// One decoded raster packet: a grid of 4-bit levels.
///
/// `levels` is row-major, `cols × rows` bytes: row 0 is the northernmost,
/// column 0 the westernmost. The grid is centred on the radar; its cell
/// size comes from the product (the packet's X/Y scale is PUP display
/// scaling, not the cell size).
#[derive(Debug, Clone, PartialEq)]
pub struct RasterGrid {
    /// Cells per row: the sum of every row's runs.
    pub cols: u32,
    pub rows: u32,
    /// Levels 0–15, `cols` bytes per row.
    pub levels: Vec<u8>,
}

impl RasterGrid {
    /// Level of the cell at `row`, `col`.
    pub fn level(&self, row: u32, col: u32) -> u8 {
        self.levels[(row * self.cols + col) as usize]
    }
}

/// Decoded contents of the Product Symbology Block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Symbology {
    /// Number of data layers declared by the block.
    pub layer_count: u16,
    /// Radial packets, in file order.
    pub radials: Vec<RadialData>,
    /// Raster packets, in file order.
    pub rasters: Vec<RasterGrid>,
    /// Graphic packets (storm products), in file order.
    pub graphics: Vec<GraphicPacket>,
    /// Packet codes that were not decoded: an unknown one ended decoding of
    /// its layer; a known graphic one (wind barbs, cell trends) was passed.
    pub skipped_packets: SmallVec<[u16; 4]>,
}

/// Decodes the Product Symbology Block.
///
/// `message` is the logical (decompressed) message starting at the Message
/// Header; `offset_halfwords` is PDB HW55–56.
pub fn decode(message: &[u8], offset_halfwords: u32) -> Result<Symbology, ParseError> {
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
                code if PACKET_RASTER.contains(&code) => symbology.rasters.push(decode_raster_packet(&mut layer)?),
                code if graphic::handles(code) => {
                    let mut decoded = Vec::new();
                    graphic::decode_packet(code, &mut layer, &mut decoded)?;
                    for d in decoded {
                        match d {
                            graphic::Decoded::Packet(p) => symbology.graphics.push(p),
                            graphic::Decoded::Skipped(code) => symbology.skipped_packets.push(code),
                        }
                    }
                }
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
fn decode_radial_packet(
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

/// Decodes one raster packet (ICD Figure 3-11). `r` is positioned just after
/// the packet code.
///
/// Header halfwords after the code: `0x8000`, `0x00C0`, I and J start,
/// X scale (integer, fraction), Y scale (integer, fraction), the number of
/// rows and the packing descriptor. Then each row: its byte count (not
/// counting itself), then `run << 4 | level` bytes. There is no column
/// count: the width is the sum of the first row's runs, and every other row
/// must add up to it.
fn decode_raster_packet(r: &mut Reader<'_>) -> Result<RasterGrid, ParseError> {
    // Op flags (2), I / J start (2), X / Y scale integer and fraction (4).
    r.bytes(8 * 2)?;
    let rows = usize::from(r.u16()?);
    let _packing = r.u16()?;
    let mut levels = Vec::new();
    let mut cols = 0;
    for row in 0..rows {
        let count = usize::from(r.u16()?);
        let runs = r.bytes(count)?;
        let width: usize = runs.iter().map(|&b| usize::from(b >> 4)).sum();
        if row == 0 {
            cols = width;
            levels.reserve(cols * rows);
        } else if width != cols {
            return Err(ParseError::RasterRowWidth { row, expected: cols, found: width });
        }
        for &byte in runs {
            levels.extend(std::iter::repeat_n(byte & 0x0F, usize::from(byte >> 4)));
        }
    }
    Ok(RasterGrid { cols: cols as u32, rows: rows as u32, levels })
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
pub(crate) struct Reader<'a> {
    buf: &'a [u8],
    /// Absolute offset of `buf[0]` within the message, for error reporting.
    base: usize,
}

impl<'a> Reader<'a> {
    /// Creates a reader starting at `offset` within `buf`.
    pub(crate) fn at(buf: &'a [u8], offset: usize) -> Result<Self, ParseError> {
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

    /// Absolute offset of the next byte within the message.
    pub(crate) fn offset(&self) -> usize {
        self.base
    }

    /// Consumes and returns every remaining byte.
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        let rest = self.buf;
        self.base += rest.len();
        self.buf = &[];
        rest
    }

    /// True when no bytes remain.
    pub(crate) fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Consumes and returns the next `n` bytes.
    pub(crate) fn bytes(&mut self, n: usize) -> Result<&'a [u8], ParseError> {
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
    pub(crate) fn sub(&mut self, n: usize) -> Result<Reader<'a>, ParseError> {
        let base = self.base;
        Ok(Reader {
            buf: self.bytes(n)?,
            base,
        })
    }

    /// Reads a big-endian `u16`.
    pub(crate) fn u16(&mut self) -> Result<u16, ParseError> {
        self.bytes(2).map(BigEndian::read_u16)
    }

    /// Reads a big-endian `i16`.
    pub(crate) fn i16(&mut self) -> Result<i16, ParseError> {
        self.bytes(2).map(BigEndian::read_i16)
    }

    /// Reads a big-endian `u32`.
    pub(crate) fn u32(&mut self) -> Result<u32, ParseError> {
        self.bytes(4).map(BigEndian::read_u32)
    }

    /// Consumes a `-1` (0xFFFF) divider.
    pub(crate) fn divider(&mut self) -> Result<(), ParseError> {
        let offset = self.base;
        match self.u16()? {
            DIVIDER => Ok(()),
            found => Err(ParseError::BadDivider { offset, found }),
        }
    }
}
