use super::*;

trait Array: Sized {
    type SignedNumber;
    type UnsignedNumber;
    fn len() -> usize;

    fn from_slice(bytes: &[u8]) -> Option<(Self, &[u8])>;
    fn be_to_signed(self) -> Self::SignedNumber;
    fn be_to_unsigned(self) -> Self::UnsignedNumber;
}
macro_rules! impl_array {
    ($len:literal => $signed:tt $unsigned:tt) => {
        impl Array for [u8; $len] {
            type SignedNumber = $signed;
            type UnsignedNumber = $unsigned;

            fn from_slice(bytes: &[u8]) -> Option<(Self, &[u8])> {
                //let mut res = Self::default();
                match bytes {
                    [a, rest @ ..] => Some(([*a], rest)),
                    _ => None,
                }
            }
            fn len() -> usize {
                $len
            }
            fn be_to_signed(self) -> Self::SignedNumber {
                Self::SignedNumber::from_be_bytes(self)
            }
            fn be_to_unsigned(self) -> Self::UnsignedNumber {
                Self::UnsignedNumber::from_be_bytes(self)
            }
        }
    };
}

impl_array!(1 => i8 u8);
//impl_array!(4 => i32 u32);

impl Array for [u8; 2] {
    type SignedNumber = i16;
    type UnsignedNumber = u16;

    fn from_slice(bytes: &[u8]) -> Option<(Self, &[u8])> {
        match bytes {
            &[a, b, rest @ ..] => Some(([*a, *b], rest)),
            _ => None,
        }
    }
    fn len() -> usize {
        2
    }
    fn be_to_signed(self) -> Self::SignedNumber {
        Self::SignedNumber::from_be_bytes(self)
    }
    fn be_to_unsigned(self) -> Self::UnsignedNumber {
        Self::UnsignedNumber::from_be_bytes(self)
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
}

impl Parser<'_> {
    fn read_bytes<A>(&mut self) -> Result<A, Error>
    where
        A: Array,
    {
        let (res, rest) = A::from_slice(self.bytes).ok_or(Error::UnexpectedEof)?;
        self.bytes = rest;

        Ok(res)
    }

    fn read_i16(&mut self) -> Result<i16, Error> {
        Ok(self.read_bytes::<[u8; 2]>()?.be_to_signed())
    }

    fn read_u16(&mut self) -> Result<u16, Error> {
        match self.bytes {
            [a, b, rest @ ..] => {
                self.bytes = rest;
                Ok(u16::from_be_bytes([*a, *b]))
            }
            _ => Err(Error::UnexpectedEof),
        }
    }
}

impl RadialDataPacket {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let mut parser = Parser { bytes };

        let n = parser.read_u16()?;
        Ok(Self { n })
    }
}
