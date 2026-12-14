//! The slice of big.js the market calculations use: exact `minus` and `times`, `div` rounded to
//! 20 decimal places half-up (`Big.DP`, `Big.RM`), and `toNumber`. Signed zeros follow big.js.

use std::cmp::Ordering;

use num_bigint::BigUint;

use super::NumInput;
use super::digits::{is_big_numeric, js_string};

const DIV_DECIMALS: i64 = 20;
/// Exponents past this are refused instead of allocating `10^exponent`.
const MAX_EXPONENT: i64 = 100_000;

/// `coefficient × 10^exponent`, with a sign that zero keeps.
#[derive(Debug, Clone)]
pub(crate) struct Big {
    negative: bool,
    coefficient: BigUint,
    exponent: i64,
}

impl Big {
    /// `toBig` in `apps/terminal/src/lib/trade/numbers.ts`.
    pub fn from_input(value: NumInput) -> Option<Self> {
        match value {
            NumInput::Missing => None,
            NumInput::Num(number) if !number.is_finite() => None,
            NumInput::Num(number) if number == 0.0 && number.is_sign_negative() => {
                Self::parse("-0")
            }
            NumInput::Num(number) => Self::parse(&js_string(number)),
            NumInput::Str(text) => Self::parse(crate::js::trim(text)),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || !is_big_numeric(text) {
            return None;
        }
        let (negative, text) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (mantissa, exponent) = match text.find(['e', 'E']) {
            Some(at) => (&text[..at], text[at + 1..].parse::<i64>().ok()?),
            None => (text, 0),
        };
        let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let exponent = exponent - fraction.len() as i64;
        if exponent.abs() > MAX_EXPONENT {
            return None;
        }
        let digits = format!("{integer}{fraction}");
        let coefficient = BigUint::parse_bytes(digits.as_bytes(), 10)?;
        Some(Self {
            negative,
            coefficient,
            exponent,
        })
    }

    pub fn is_zero(&self) -> bool {
        self.coefficient == BigUint::ZERO
    }

    fn zero(negative: bool) -> Self {
        Self {
            negative,
            coefficient: BigUint::ZERO,
            exponent: 0,
        }
    }

    fn scaled(&self, exponent: i64) -> BigUint {
        &self.coefficient * BigUint::from(10u8).pow((self.exponent - exponent) as u32)
    }

    pub fn minus(&self, other: &Self) -> Self {
        // big.js: zero operands keep or flip the other's sign; n - n is +0.
        match (self.is_zero(), other.is_zero()) {
            (true, true) => return Self::zero(self.negative && !other.negative),
            (true, false) => {
                return Self {
                    negative: !other.negative,
                    ..other.clone()
                };
            }
            (false, true) => return self.clone(),
            (false, false) => {}
        }
        let exponent = self.exponent.min(other.exponent);
        let (a, b) = (self.scaled(exponent), other.scaled(exponent));
        if self.negative != other.negative {
            return Self {
                negative: self.negative,
                coefficient: a + b,
                exponent,
            };
        }
        match a.cmp(&b) {
            Ordering::Equal => Self::zero(false),
            Ordering::Greater => Self {
                negative: self.negative,
                coefficient: a - b,
                exponent,
            },
            Ordering::Less => Self {
                negative: !self.negative,
                coefficient: b - a,
                exponent,
            },
        }
    }

    pub fn times(&self, other: &Self) -> Self {
        Self {
            negative: self.negative != other.negative,
            coefficient: &self.coefficient * &other.coefficient,
            exponent: self.exponent + other.exponent,
        }
    }

    /// The divisor must be non-zero.
    pub fn div(&self, other: &Self) -> Self {
        let negative = self.negative != other.negative;
        if self.is_zero() {
            return Self::zero(negative);
        }
        // q = |self / other| × 10^20, rounded half-up.
        let shift = self.exponent - other.exponent + DIV_DECIMALS;
        let ten = BigUint::from(10u8);
        let (numerator, denominator) = if shift >= 0 {
            (
                &self.coefficient * ten.pow(shift as u32),
                other.coefficient.clone(),
            )
        } else {
            (
                self.coefficient.clone(),
                &other.coefficient * ten.pow((-shift) as u32),
            )
        };
        let mut quotient = &numerator / &denominator;
        let remainder = numerator - &quotient * &denominator;
        if remainder * 2u8 >= denominator {
            quotient += 1u8;
        }
        Self {
            negative,
            coefficient: quotient,
            exponent: -DIV_DECIMALS,
        }
    }

    /// `Number(big.toString())`.
    pub fn to_number(&self) -> f64 {
        let sign = if self.negative { "-" } else { "" };
        format!("{sign}{}e{}", self.coefficient, self.exponent)
            .parse()
            .expect("decimal literal parses")
    }
}
