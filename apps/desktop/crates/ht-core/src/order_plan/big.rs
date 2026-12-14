//! The slice of big.js the order builders use: exact add, subtract, multiply and compare, and
//! division rounded to 20 decimal places (`Big.DP`) in a chosen mode. Values are `mantissa *
//! 10^exponent` with no trailing zeros in the mantissa.

use std::cmp::Ordering;

use num_bigint::{BigInt, Sign};

/// `Big.DP`: decimal places a quotient keeps.
pub const DIV_DP: u32 = 20;

/// Exponents past this are refused. Far beyond any price or size, and it keeps every product and
/// sum to a few million digits.
const MAX_EXPONENT: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    /// `Big.roundDown`: toward zero.
    Down,
    /// `Big.roundHalfUp`, the default: nearest, halves away from zero.
    HalfUp,
    /// `Big.roundUp`: away from zero.
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BigError {
    /// An exponent past a million digits either way.
    OutOfRange,
    DivisionByZero,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Big {
    mantissa: BigInt,
    exponent: i64,
}

impl Big {
    pub fn zero() -> Self {
        Self::from_int(0)
    }

    pub fn from_int(value: i64) -> Self {
        Self::new(BigInt::from(value), 0)
    }

    pub fn pow10(power: u32) -> Self {
        Self::new(BigInt::from(1), i64::from(power))
    }

    fn new(mut mantissa: BigInt, mut exponent: i64) -> Self {
        if mantissa.sign() == Sign::NoSign {
            return Self {
                mantissa,
                exponent: 0,
            };
        }
        let ten = BigInt::from(10);
        loop {
            let (quotient, remainder) = (&mantissa / &ten, &mantissa % &ten);
            if remainder.sign() != Sign::NoSign {
                break;
            }
            mantissa = quotient;
            exponent += 1;
        }
        Self { mantissa, exponent }
    }

    /// `new Big(string)`: `-?(\d+(\.\d*)?|\.\d+)(e[+-]?\d+)?`, case-insensitive, untrimmed.
    /// `Ok(None)` when the grammar fails.
    pub fn parse(text: &str) -> Result<Option<Self>, BigError> {
        let (negative, unsigned) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
            Some(at) => (&unsigned[..at], Some(&unsigned[at + 1..])),
            None => (unsigned, None),
        };
        let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let is_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        if !is_digits(int) || !is_digits(frac) || (int.is_empty() && frac.is_empty()) {
            return Ok(None);
        }
        let exponent = match exponent {
            None => 0,
            Some(exponent) => {
                let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
                if digits.is_empty() || !is_digits(digits) {
                    return Ok(None);
                }
                let magnitude = digits.trim_start_matches('0').parse::<i64>().unwrap_or(
                    if digits.trim_start_matches('0').is_empty() {
                        0
                    } else {
                        i64::MAX
                    },
                );
                if magnitude > MAX_EXPONENT {
                    return Err(BigError::OutOfRange);
                }
                if exponent.starts_with('-') {
                    -magnitude
                } else {
                    magnitude
                }
            }
        };
        let digits = format!("{int}{frac}");
        let mut value: BigInt = digits.parse().expect("checked digits");
        if negative {
            value = -value;
        }
        let big = Self::new(value, exponent - frac.len() as i64);
        big.check_range()?;
        Ok(Some(big))
    }

    /// `new Big(number)`: the number's shortest round-trip decimal, like `String(n)`.
    /// `None` for NaN and the infinities.
    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        let text = format!("{value:e}");
        Self::parse(&text).ok().flatten()
    }

    fn check_range(&self) -> Result<(), BigError> {
        let digits = self.mantissa.magnitude().bits() as i64 / 3;
        if self.exponent.abs() > MAX_EXPONENT || digits > MAX_EXPONENT {
            return Err(BigError::OutOfRange);
        }
        Ok(())
    }

    pub fn is_zero(&self) -> bool {
        self.mantissa.sign() == Sign::NoSign
    }

    pub fn is_negative(&self) -> bool {
        self.mantissa.sign() == Sign::Minus
    }

    fn aligned(&self, other: &Self) -> (BigInt, BigInt, i64) {
        let exponent = self.exponent.min(other.exponent);
        let scale = |big: &Self| &big.mantissa * pow10((big.exponent - exponent) as u64);
        (scale(self), scale(other), exponent)
    }

    pub fn plus(&self, other: &Self) -> Result<Self, BigError> {
        let (a, b, exponent) = self.aligned(other);
        let sum = Self::new(a + b, exponent);
        sum.check_range()?;
        Ok(sum)
    }

    pub fn minus(&self, other: &Self) -> Result<Self, BigError> {
        let (a, b, exponent) = self.aligned(other);
        let difference = Self::new(a - b, exponent);
        difference.check_range()?;
        Ok(difference)
    }

    pub fn times(&self, other: &Self) -> Result<Self, BigError> {
        let product = Self::new(
            &self.mantissa * &other.mantissa,
            self.exponent + other.exponent,
        );
        product.check_range()?;
        Ok(product)
    }

    /// `x.div(y)` under a constructor whose `RM` is `rounding`: the exact quotient rounded to
    /// `Big.DP` places.
    pub fn div(&self, other: &Self, rounding: Rounding) -> Result<Self, BigError> {
        if other.is_zero() {
            return Err(BigError::DivisionByZero);
        }
        let shift = self.exponent - other.exponent + i64::from(DIV_DP);
        let (numerator, denominator) = if shift >= 0 {
            (&self.mantissa * pow10(shift as u64), other.mantissa.clone())
        } else {
            (
                self.mantissa.clone(),
                &other.mantissa * pow10((-shift) as u64),
            )
        };
        let quotient = Self::new(
            round_quotient(&numerator, &denominator, rounding),
            -i64::from(DIV_DP),
        );
        quotient.check_range()?;
        Ok(quotient)
    }

    /// `x.round(dp, rounding)`.
    pub fn round(&self, dp: u32, rounding: Rounding) -> Self {
        let cut = -i64::from(dp) - self.exponent;
        if cut <= 0 {
            return self.clone();
        }
        let unit = pow10(cut as u64);
        Self::new(
            round_quotient(&self.mantissa, &unit, rounding),
            -i64::from(dp),
        )
    }

    /// `+x.toFixed()` / `x.toNumber()`: the nearest double.
    pub fn to_f64(&self) -> f64 {
        format!("{}e{}", self.mantissa, self.exponent)
            .parse()
            .expect("integer mantissa and exponent always parse")
    }

    /// `x.toFixed()`: plain notation, every digit, `-` only on nonzero negatives.
    pub fn to_fixed(&self) -> String {
        self.to_fixed_dp(0)
    }

    /// `x.toFixed(dp)` for a value already holding at most `dp` places: zero-padded.
    pub fn to_fixed_dp(&self, dp: u32) -> String {
        let places = (-self.exponent).max(i64::from(dp)) as usize;
        let scaled =
            self.mantissa.magnitude() * pow10((self.exponent + places as i64) as u64).magnitude();
        let digits = format!("{scaled:0>width$}", width = places + 1);
        let (int, frac) = digits.split_at(digits.len() - places);
        let sign = if self.is_negative() { "-" } else { "" };
        if frac.is_empty() {
            format!("{sign}{int}")
        } else {
            format!("{sign}{int}.{frac}")
        }
    }
}

impl Ord for Big {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a, b, _) = self.aligned(other);
        a.cmp(&b)
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn pow10(power: u64) -> BigInt {
    BigInt::from(10).pow(u32::try_from(power).expect("exponents stay in range"))
}

/// `numerator / denominator` to an integer in the given mode.
fn round_quotient(numerator: &BigInt, denominator: &BigInt, rounding: Rounding) -> BigInt {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder.sign() == Sign::NoSign {
        return quotient;
    }
    let away = match rounding {
        Rounding::Down => false,
        Rounding::Up => true,
        Rounding::HalfUp => remainder.magnitude() * 2u32 >= *denominator.magnitude(),
    };
    if !away {
        return quotient;
    }
    let negative = (numerator.sign() == Sign::Minus) != (denominator.sign() == Sign::Minus);
    if negative { quotient - 1 } else { quotient + 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(text: &str) -> Big {
        Big::parse(text).unwrap().unwrap()
    }

    #[test]
    fn parses_and_prints_like_big_js() {
        for (input, fixed) in [
            ("4.2e3", "4200"),
            ("4.2E-3", "0.0042"),
            (".5", "0.5"),
            ("5.", "5"),
            ("-000123.4500", "-123.45"),
            ("-0", "0"),
            ("1e-7", "0.0000001"),
        ] {
            assert_eq!(big(input).to_fixed(), fixed, "{input}");
        }
        for invalid in ["", " 1", "+5", "1e", "e5", "0x10", "NaN", "1.2.3", "."] {
            assert_eq!(Big::parse(invalid), Ok(None), "{invalid:?}");
        }
        assert_eq!(Big::parse("1e1000001"), Err(BigError::OutOfRange));
        assert_eq!(big("1.5").to_fixed_dp(2), "1.50");
        assert_eq!(big("-0.5").to_fixed_dp(2), "-0.50");
        assert_eq!(Big::zero().to_fixed_dp(2), "0.00");
    }

    #[test]
    fn divides_to_twenty_places() {
        let third = big("1").div(&big("3"), Rounding::HalfUp).unwrap();
        assert_eq!(third.to_fixed(), "0.33333333333333333333");
        let two_thirds = big("2").div(&big("3"), Rounding::HalfUp).unwrap();
        assert_eq!(two_thirds.to_fixed(), "0.66666666666666666667");
        let down = big("2").div(&big("3"), Rounding::Down).unwrap();
        assert_eq!(down.to_fixed(), "0.66666666666666666666");
        let up = big("-1").div(&big("3"), Rounding::Up).unwrap();
        assert_eq!(up.to_fixed(), "-0.33333333333333333334");
        assert_eq!(
            big("1").div(&Big::zero(), Rounding::HalfUp),
            Err(BigError::DivisionByZero)
        );
    }

    #[test]
    fn rounds_in_each_mode() {
        assert_eq!(big("2.5").round(0, Rounding::HalfUp).to_fixed(), "3");
        assert_eq!(big("-2.5").round(0, Rounding::HalfUp).to_fixed(), "-3");
        assert_eq!(big("-2.5").round(0, Rounding::Down).to_fixed(), "-2");
        assert_eq!(big("2.01").round(1, Rounding::Up).to_fixed(), "2.1");
    }

    #[test]
    fn converts_numbers_like_js() {
        assert_eq!(Big::from_f64(25.5).unwrap().to_fixed(), "25.5");
        assert_eq!(Big::from_f64(0.1).unwrap().to_fixed(), "0.1");
        assert_eq!(
            Big::from_f64(1e21).unwrap().to_fixed(),
            "1".to_owned() + &"0".repeat(21)
        );
        assert!(Big::from_f64(f64::NAN).is_none());
        assert_eq!(big("0.1").to_f64(), 0.1);
    }
}
