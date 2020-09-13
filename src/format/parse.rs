use super::*;
use nom::{
    bytes::complete::{tag, take},
    combinator::{map, map_res},
    error::{ErrorKind, ParseError},
    number::complete::{be_i16, be_u16},
    sequence::tuple,
    IResult,
};
use std::ops::RangeBounds;

impl ParseError<&[u8]> for Error {
    fn from_error_kind(_input: &[u8], kind: ErrorKind) -> Self {
        Error::OfKind { kind, inner: None }
    }

    fn append(_input: &[u8], kind: ErrorKind, other: Self) -> Self {
        Error::OfKind {
            kind,
            inner: Some(Box::new(other)),
        }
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
            mut input,
            (
                _,
                first_range_bin,
                range_bins_per_radial,
                center_i,
                center_j,
                scale_factor,
                num_radials,
            ),
        ) = tuple((
            tag(&[0xAF, 0x1F]),
            be_u16_range(0..=460),
            be_u16_range(1..=460),
            be_i16_range(-2048..=2047),
            be_i16_range(-2048..=2047),
            map(be_u16_range(1..=8000), ScaledInteger3),
            be_u16_range(1..=400),
        ))(input)?;

        let mut range_bins =
            Vec::with_capacity(num_radials as usize * range_bins_per_radial as usize / 2);
        let mut radials = Vec::with_capacity(num_radials as usize);

        //struct ParseRadial {
        //    start_angle: ScaledInteger1,
        //    angle_delta: ScaledInteger1,
        //    rle_range_bins: SmallVec<[u8; 512]>,
        //}

        for _radial in 0..num_radials {
            let (i, (rle_halfwords_per_radial, start_angle, angle_delta)) = tuple((
                be_u16_range(1..=230),
                map(be_u16_range(0..3600), ScaledInteger1),
                map(be_u16_range(0..=20), ScaledInteger1),
            ))(input)?;
            let (i, rle_data) = take(rle_halfwords_per_radial * 2)(i)?;
            let start_index = range_bins.len();

            let mut accum = 0;
            for (index, value) in rle_data
                .into_iter()
                .flat_map(|byte| {
                    let count = byte >> 4;
                    let value = byte & 0x0F;
                    std::iter::repeat(value).take(count as usize)
                })
                .enumerate()
            {
                if index % 2 == 0 {
                    accum = value << 4;
                    continue;
                }
                range_bins.push(accum | value);
                accum = 0;

                if index >= range_bins_per_radial as usize {
                    return Err(nom::Err::Error(Error::append(
                        input,
                        ErrorKind::MapRes,
                        Error::TooManyRangeBins,
                    )));
                }
            }

            if range_bins.len() - start_index != range_bins_per_radial as usize {
                return Err(nom::Err::Error(Error::append(
                    input,
                    ErrorKind::MapRes,
                    Error::TooFewRangeBins,
                )));
            }

            input = i;
            radials.push(Radial {
                start_angle,
                angle_delta,
                start: start_index,
            })
        }

        let radials = Radials {
            first_range_bin,
            range_bins_per_radial,
            range_bins,
            radials,
        };

        Ok((
            input,
            Self {
                //first_range_bin,
                //range_bins_per_radial,
                center_i,
                center_j,
                scale_factor,
                //num_radials,
                //rle_halfwords_per_radial,
                //radial_start_angle,
                //radial_angle_delta,
                radials,
            },
        ))
    }
}
