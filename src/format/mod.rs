use chrono::{DateTime, Utc};
use thiserror::Error;

mod parse;
pub mod scaled_int;
use scaled_int::*;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error("todo")]
    UnexpectedEof,

    #[error("todo")]
    FieldOutOfRange,

    #[error("todo")]
    TooManyRangeBins,

    #[error("todo")]
    TooFewRangeBins,

    #[error("{kind:?}")]
    OfKind {
        kind: nom::error::ErrorKind,
        #[source]
        inner: Option<Box<Error>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    wmo_header: WmoHeader,

    msg: MessageHeader,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphicProductMessage {
    latitude: ScaledInteger3<i32>,
    longitude: ScaledInteger3<i32>,
    altitude: i16,
    //product_code: ProductCode,
    op_mode: OperationalMode,
    volume_coverage_pattern: u16,
    sequence_number: i16,
    scan_number: u16,
    //scan_start: DateTime<Utc>,
    //generated: DateTime<Utc>,
    product_specific_codes_0: [u16; 10],
    elevation_num: u16,
    product_specific_codes_1: [u8; 32],
    version: u8,
    //symbology: Option<Symbology>,
    // graphic
    // tabular
}

#[derive(Debug, Clone, PartialEq)]
pub enum OperationalMode {
    Maintenance,
    CleanAir,
    Precipitation,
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
    center_i: i16,
    center_j: i16,
    // .001 to 8.000
    scale_factor: ScaledInteger3<u16>,
    radials: Radials,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Radials {
    first_range_bin: u16,
    range_bins_per_radial: u16,
    range_bins: Box<[u8]>,
    radials: Box<[Radial]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Radial {
    // [0.0, 359.9]
    start_angle: ScaledInteger1<u16>,
    // 0.0 to 2.0
    angle_delta: ScaledInteger1<u16>,
    start: usize,
    //ranges: SmallVec<[u8; 256]>,
}

impl Radials {
    pub fn iter(&self) -> RadialsIter<'_> {
        RadialsIter {
            range_bins_per_radial: self.range_bins_per_radial,
            range_bins: &self.range_bins,
            radials: &self.radials,
        }
    }
}

pub struct RadialsIter<'a> {
    range_bins_per_radial: u16,
    range_bins: &'a [u8],
    radials: &'a [Radial],
}

impl<'a> Iterator for RadialsIter<'a> {
    type Item = RadialView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.radials.is_empty() {
            return None;
        }

        let stride = (self.range_bins_per_radial + 1) >> 1;
        let (range_bins, range_bins_rest) = self.range_bins.split_at(stride as usize);
        let (radial, radials) = (&self.radials[0], &self.radials[1..]);

        self.range_bins = range_bins_rest;
        self.radials = radials;

        Some(RadialView {
            range_bins_per_radial: self.range_bins_per_radial,
            range_bins,
            radial,
        })
    }
}

pub struct RadialView<'a> {
    range_bins_per_radial: u16,
    range_bins: &'a [u8],
    radial: &'a Radial,
}

impl std::ops::Deref for RadialView<'_> {
    type Target = Radial;

    fn deref(&self) -> &Self::Target {
        &self.radial
    }
}

impl RadialView<'_> {
    pub fn iter(&self) -> RadialViewIter<'_> {
        RadialViewIter {
            range_bins: self.range_bins,
            index: 0,
            length: self.range_bins_per_radial as usize,
        }
    }
}

pub struct RadialViewIter<'a> {
    range_bins: &'a [u8],
    index: usize,
    length: usize,
}

impl Iterator for RadialViewIter<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index == self.length {
            return None;
        }

        let b = self.range_bins[self.index >> 1];
        let res = if self.index % 2 == 0 {
            b >> 4
        } else {
            b & 0x0F
        };

        self.index += 1;
        Some(res)
    }
}
