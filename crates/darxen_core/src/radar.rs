//! NEXRAD Level III product decoding.
//!
//! [`parse`] runs the whole pipeline; each stage is its own module, named
//! after the part of the product it reads (ICD 2620001):
//!
//! 1. [`wmo`]: skip the variable WMO / NOAAPort preamble ([`wmo::frame`]).
//! 2. [`header`] + [`pdb`]: the fixed 120-byte prefix, the Message Header and
//!    Product Description Block ([`parse_headers`]).
//! 3. [`compression`]: bzip2-decompress the payload if PDB HW51 says so.
//! 4. [`symbology`]: the radial display-data packets, and [`graphic`] the
//!    storm products' symbols, tracks and detections.
//! 5. [`alphanumeric`]: the Tabular and Graphic Alphanumeric Blocks, the
//!    text pages some products carry.
//!
//! [`RadarRaster`] then resamples a decoded sweep onto a regular polar grid
//! with a colour palette, the form both renderers draw, and gathers the
//! [`RadarMetadata`] displays label it with. [`product_info`] lists the
//! products it supports.
//!
//! [`parse_summary`] reads only the headers, and [`list_frames`] uses it to
//! find the loop in a directory of files; [`classify_cuts`] tells a loop's
//! SAILS repeats from its ordinary cuts.

pub mod alphanumeric;
pub mod compression;
pub mod cuts;
mod error;
pub mod graphic;
pub mod header;
pub mod pdb;
pub mod palette;
pub mod product_info;
mod raster;
mod summary;
pub mod symbology;
pub mod wmo;

use std::io::Cursor;

use binrw::BinRead;

pub use cuts::{classify_cuts, CutKey, CutKind};
pub use error::ParseError;
pub use product_info::{ProductFamily, Units};
pub use raster::{
    LayerKft, Level, MaxValue, PrecipPeriod, RadarMetadata, RadarRaster, RasterError, SweepGeometry, TexelKind, Threshold, ValueRange,
    ValueScale, half_float,
};
pub use summary::{
    list_frames, parse_summary, read_summary, FrameListing, FrameSummary, ListedFrame, SUMMARY_READ_BYTES,
};

use alphanumeric::{GraphicBlock, TabularBlock};
use compression::Compression;
use header::{MessageHeader, MESSAGE_HEADER_LEN};
use pdb::{ProductDescription, PDB_LEN};
use symbology::Symbology;
use wmo::WmoHeader;

/// Byte offset (from message start) of the first byte after the PDB, i.e. HW61.
pub const PAYLOAD_OFFSET: usize = MESSAGE_HEADER_LEN + PDB_LEN;

/// A fully decoded Level III product.
#[derive(Debug, Clone, PartialEq)]
pub struct Level3Product {
    /// WMO heading and AWIPS ID, if a recognizable preamble was present.
    pub wmo: Option<WmoHeader>,
    /// Message Header Block.
    pub header: MessageHeader,
    /// Product Description Block.
    pub description: ProductDescription,
    /// How the payload was encoded on the wire.
    pub compression: Compression,
    /// Product Symbology Block, if the product has one.
    pub symbology: Option<Symbology>,
    /// Graphic Alphanumeric Block, if the product has one.
    pub graphic: Option<GraphicBlock>,
    /// Tabular Alphanumeric Block, if the product has one.
    pub tabular: Option<TabularBlock>,
}

impl Level3Product {
    /// The symbology block's graphic packets (none without one).
    pub fn graphics(&self) -> &[graphic::GraphicPacket] {
        self.symbology.as_ref().map_or(&[], |s| s.graphics.as_slice())
    }
}

/// Reads the Message Header and PDB from a message that starts at HW1
/// (see [`wmo::frame`]).
pub fn parse_headers(message: &[u8]) -> Result<(MessageHeader, ProductDescription), ParseError> {
    let prefix = message.get(..PAYLOAD_OFFSET).ok_or(ParseError::Truncated {
        offset: 0,
        needed: PAYLOAD_OFFSET,
        available: message.len(),
    })?;
    let mut cursor = Cursor::new(prefix);
    let header = MessageHeader::read(&mut cursor)?;
    let description = ProductDescription::read(&mut cursor)?;
    Ok((header, description))
}

/// Decodes a complete Level III file, preamble included.
pub fn parse(file: &[u8]) -> Result<Level3Product, ParseError> {
    let framed = wmo::frame(file)?;
    let (header, description) = parse_headers(framed.message)?;
    let compression = compression::detect(framed.message)?;
    let logical = compression::materialize_payload(framed.message)?;

    let symbology = match description.symbology_offset {
        0 => None,
        offset => Some(symbology::decode(&logical, offset)?),
    };
    let graphic = match description.graphic_offset {
        0 => None,
        offset => Some(alphanumeric::decode_graphic(&logical, offset)?),
    };
    let tabular = match description.tabular_offset {
        0 => None,
        offset => Some(alphanumeric::decode_tabular(&logical, offset)?),
    };

    Ok(Level3Product {
        wmo: framed.wmo_header(),
        header,
        description,
        compression,
        symbology,
        graphic,
        tabular,
    })
}
