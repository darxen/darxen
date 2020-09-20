use num::ToPrimitive;

macro_rules! impl_scaled_integer {
    ($($name:ident: $precision_decimals:literal,)*) => {$(
        #[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name<N>(N);

        impl<N> $name<N>
        where
            N: ToPrimitive + Copy,
        {
            pub fn new(n: N) -> Self {
                Self(n)
            }

            fn scaling_factor() -> u64 {
                const PRECISION_DECIMALS: u32 = $precision_decimals;
                10u64.pow(PRECISION_DECIMALS)
            }

            //fn integer_portion(&self) -> N {
            //    self.0 / N
            //}

            pub fn as_f32(&self) -> f32 {
                self.0.to_f32().unwrap_or(f32::NAN) / Self::scaling_factor() as f32
            }

            pub fn as_f64(&self) -> f64 {
                self.0.to_f64().unwrap_or(f64::NAN) / Self::scaling_factor() as f64
            }
        }

        //impl<N> std::fmt::Display for $name<N>
        //where
        //    N: ToPrimitive + Copy,
        //{
        //    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {

        //        write!(f,
        //    }
        //}


    )*};
}

impl_scaled_integer!(
    ScaledInteger1: 1,
    ScaledInteger2: 2,
    ScaledInteger3: 3,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenths_precision() {
        assert_eq!(ScaledInteger1::<u32>(123).as_f32(), 12.3);
    }

    #[test]
    fn hundreths_precision() {
        assert_eq!(ScaledInteger2::<i16>(-12345).as_f32(), -123.45);
    }

    #[test]
    fn thousandths_precision() {
        assert_eq!(ScaledInteger3::<i32>(123456789).as_f32(), 123456.789);
    }

    #[test]
    fn f32_truncates() {
        assert_eq!(
            ScaledInteger3::<u64>(u64::MAX).as_f32(),
            18446745000000000.0
        );
    }
}
