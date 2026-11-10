//! `darxen_core`: NEXRAD Level III product decoding.
//!
//! Pipeline:
//!
//! 1. [`wmo::frame`]: skip the variable WMO / NOAAPort preamble.
//! 2. [`header::MessageHeader`] + [`pdb::ProductDescription`]: fixed 120-byte prefix.
//! 3. [`decompress::materialize_payload`]: bzip2-decompress the payload if PDB HW51 says so.
//! 4. [`symbology::decode_symbology`]: radial display-data packets.
//!
//! [`parse`] runs all four stages.

pub mod decompress;
pub mod error;
pub mod header;
pub mod overlay;
pub mod pdb;
pub mod raster;
pub mod symbology;
pub mod wmo;

use std::io::Cursor;

use binrw::BinRead;

pub use decompress::{detect_compression, materialize_payload, Compression};
pub use error::ParseError;
pub use overlay::{
    parse_cities, parse_cities_bytes, project_cities, project_cities_bytes, project_parsed_cities,
    project_shapefile, project_shapefile_bytes, CityPoint, LineSegments, OverlayError,
    OverlayStats, ParsedCity, ParsedLayer, RadarProjection,
};
pub use header::{nexrad_datetime, MessageHeader, MESSAGE_HEADER_LEN};
pub use pdb::{OperationalMode, ProductDescription, PDB_LEN};
pub use raster::{RadarRaster, RasterError};
pub use symbology::{decode_symbology, Radial, RadialData, RadialEncoding, Symbology};
pub use wmo::{find_message_start, frame, Framed, WmoHeader};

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
}

/// Reads the Message Header and PDB from a message that starts at HW1.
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
    let framed = frame(file)?;
    let (header, description) = parse_headers(framed.message)?;
    let compression = detect_compression(framed.message)?;
    let logical = materialize_payload(framed.message)?;

    let symbology = match description.symbology_offset {
        0 => None,
        offset => Some(decode_symbology(&logical, offset)?),
    };

    Ok(Level3Product {
        wmo: framed.wmo_header(),
        header,
        description,
        compression,
        symbology,
    })
}
