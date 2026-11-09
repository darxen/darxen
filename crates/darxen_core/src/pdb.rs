//! Product Description Block: halfwords 10–60, 102 bytes, big-endian.
//!
//! Halfword numbers in this module follow the ICD convention of counting from
//! the start of the Message Header, so HW51 lives at message byte offset 100.

use binrw::BinRead;
use chrono::{DateTime, Utc};

use crate::header::nexrad_datetime;

/// Size of the Product Description Block in bytes.
pub const PDB_LEN: usize = 102;

/// The 102-byte Product Description Block (ICD 2620001, Figure 3-6).
///
/// Product-dependent parameters are stored raw; their meaning depends on
/// `product_code` (ICD Table V).
#[derive(BinRead, Debug, Clone, PartialEq, Eq)]
#[br(big, magic = b"\xFF\xFF")] // HW10: block divider (-1)
pub struct ProductDescription {
    /// HW11–12: radar latitude in thousandths of a degree.
    pub latitude_raw: i32,
    /// HW13–14: radar longitude in thousandths of a degree.
    pub longitude_raw: i32,
    /// HW15: radar height in feet above mean sea level.
    pub height_ft: i16,
    /// HW16: product code.
    pub product_code: i16,
    /// HW17: operational mode, see [`ProductDescription::operational_mode`].
    pub operational_mode_raw: i16,
    /// HW18: volume coverage pattern.
    pub vcp: i16,
    /// HW19: sequence number of the request.
    pub sequence_number: i16,
    /// HW20: volume scan number (1–80, rolls over).
    pub volume_scan_number: u16,
    /// HW21: volume scan date (modified Julian).
    pub volume_scan_date: u16,
    /// HW22–23: volume scan start time, seconds after midnight UTC.
    pub volume_scan_time: u32,
    /// HW24: generation date (modified Julian).
    pub generation_date: u16,
    /// HW25–26: generation time, seconds after midnight UTC.
    pub generation_time: u32,
    /// HW27: product-dependent parameter 1.
    pub p1: u16,
    /// HW28: product-dependent parameter 2.
    pub p2: u16,
    /// HW29: elevation number within the volume scan.
    pub elevation_number: u16,
    /// HW30: product-dependent parameter 3 (elevation angle ×10 for elevation-based products).
    pub p3: u16,
    /// HW31–46: data threshold / product-dependent level definitions.
    pub thresholds: [u16; 16],
    /// HW47: product-dependent parameter 4.
    pub p4: u16,
    /// HW48: product-dependent parameter 5.
    pub p5: u16,
    /// HW49: product-dependent parameter 6.
    pub p6: u16,
    /// HW50: product-dependent parameter 7.
    pub p7: u16,
    /// HW51: product-dependent parameter 8 (compression method on compressible products).
    pub p8: u16,
    /// HW52: product-dependent parameter 9 (uncompressed size MSW on compressible products).
    pub p9: u16,
    /// HW53: product-dependent parameter 10 (uncompressed size LSW on compressible products).
    pub p10: u16,
    /// HW54 (high byte): product version.
    pub version: u8,
    /// HW54 (low byte): spot blank status.
    pub spot_blank: u8,
    /// HW55–56: offset to the Product Symbology Block, in halfwords from message start (0 = absent).
    pub symbology_offset: u32,
    /// HW57–58: offset to the Graphic Alphanumeric Block, in halfwords (0 = absent).
    pub graphic_offset: u32,
    /// HW59–60: offset to the Tabular Alphanumeric Block, in halfwords (0 = absent).
    pub tabular_offset: u32,
}

/// Radar operational mode (HW17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationalMode {
    Maintenance,
    CleanAir,
    Precipitation,
    Unknown(i16),
}

impl From<i16> for OperationalMode {
    fn from(raw: i16) -> Self {
        match raw {
            0 => Self::Maintenance,
            1 => Self::CleanAir,
            2 => Self::Precipitation,
            other => Self::Unknown(other),
        }
    }
}

impl ProductDescription {
    /// Radar latitude in decimal degrees.
    pub fn latitude_deg(&self) -> f64 {
        f64::from(self.latitude_raw) / 1000.0
    }

    /// Radar longitude in decimal degrees (negative = west).
    pub fn longitude_deg(&self) -> f64 {
        f64::from(self.longitude_raw) / 1000.0
    }

    /// Decoded operational mode.
    pub fn operational_mode(&self) -> OperationalMode {
        OperationalMode::from(self.operational_mode_raw)
    }

    /// Volume scan start time.
    pub fn volume_scan_timestamp(&self) -> Option<DateTime<Utc>> {
        nexrad_datetime(self.volume_scan_date, self.volume_scan_time)
    }

    /// Product generation time.
    pub fn generation_timestamp(&self) -> Option<DateTime<Utc>> {
        nexrad_datetime(self.generation_date, self.generation_time)
    }

    /// Raw HW51 value. Only meaningful as a compression method on products the
    /// ICD lists as compressible; see [`crate::decompress::detect_compression`].
    pub fn compression_method_raw(&self) -> u16 {
        self.p8
    }

    /// Uncompressed size from HW52–53, excluding the Message Header and PDB.
    pub fn uncompressed_size(&self) -> u32 {
        (u32::from(self.p9) << 16) | u32::from(self.p10)
    }
}
