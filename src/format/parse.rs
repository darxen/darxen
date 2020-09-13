use super::*;
use nom::{
    bytes::complete::tag,
    combinator::{map, map_res},
    error::ErrorKind,
    number::complete::{be_i16, be_u16},
    sequence::tuple,
    IResult,
};
use std::ops::RangeBounds;

impl nom::error::ParseError<&[u8]> for Error {
    fn from_error_kind(_input: &[u8], kind: ErrorKind) -> Self {
        Error::OfKind(kind)
    }

    fn append(_input: &[u8], kind: ErrorKind, other: Self) -> Self {
        todo!();
    }
}

fn check_range<R, O>(range: R) -> impl Fn(O) -> Result<O, Error>
where
    R: std::ops::RangeBounds<O>,
    O: PartialOrd<O>,
{
    move |n| {
        if range.contains(&n) {
            Ok(n)
        } else {
            Err(Error::FieldOutOfRange)
        }
    }
}

fn be_i16_range<'a, R>(range: R) -> impl Fn(&'a [u8]) -> IResult<&'a [u8], i16, Error>
where
    R: RangeBounds<i16>,
{
    map_res(be_i16, check_range(range))
}

fn be_u16_range<'a, R>(range: R) -> impl Fn(&'a [u8]) -> IResult<&'a [u8], u16, Error>
where
    R: RangeBounds<u16>,
{
    map_res(be_u16, check_range(range))
}

impl RadialDataPacket {
    pub fn parse(input: &[u8]) -> IResult<&[u8], Self, Error> {
        let (
            input,
            (
                _,
                first_range_bin,
                range_bins_per_radial,
                center_i,
                center_j,
                scale_factor,
                num_radials,
                rle_halfwords_per_radial,
                radial_start_angle,
                radial_angle_delta,
            ),
        ) = tuple((
            tag(&[0xAF, 0x1F]),
            be_u16_range(0..=460),
            be_u16_range(1..=460),
            be_i16_range(-2048..=2047),
            be_i16_range(-2048..=2047),
            map(be_u16_range(1..=8000), ScaledInteger3),
            be_u16_range(1..=400),
            be_u16_range(1..=230),
            map(be_u16_range(0..3600), ScaledInteger1),
            map(be_u16_range(0..=20), ScaledInteger1),
        ))(input)?;

        Ok((
            input,
            Self {
                first_range_bin,
                range_bins_per_radial,
                center_i,
                center_j,
                scale_factor,
                num_radials,
                rle_halfwords_per_radial,
                radial_start_angle,
                radial_angle_delta,
            },
        ))
    }
}
