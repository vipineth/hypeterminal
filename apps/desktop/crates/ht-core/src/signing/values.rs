//! The primitive strings inside an action, parsed the way the SDK's valibot schemas parse them
//! (`@nktkas/hyperliquid` `api/_schemas.js`): hex is lowercased, decimals lose redundant zeros.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueError {
    Address(String),
    Cloid(String),
    Decimal(String),
    FeeRate(String),
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(input) => write!(f, "not a 20-byte 0x address: {input:?}"),
            Self::Cloid(input) => write!(f, "not a 16-byte 0x cloid: {input:?}"),
            Self::Decimal(input) => write!(f, "not an unsigned decimal: {input:?}"),
            Self::FeeRate(input) => write!(f, "not a percent like \"0.01%\": {input:?}"),
        }
    }
}

impl std::error::Error for ValueError {}

/// `Hex` in the SDK: `0x` or `0X`, then hex digits of any case.
fn parse_hex<const N: usize>(input: &str) -> Option<[u8; N]> {
    let digits = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))?;
    let mut bytes = [0u8; N];
    hex::decode_to_slice(digits, &mut bytes).ok()?;
    Some(bytes)
}

fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    write!(f, "0x{}", hex::encode(bytes))
}

/// A 20-byte account address. Always written lowercase.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Address([u8; 20]);

impl Address {
    pub fn parse(input: &str) -> Result<Self, ValueError> {
        parse_hex(input)
            .map(Self)
            .ok_or_else(|| ValueError::Address(input.to_owned()))
    }

    pub const fn from_bytes(bytes: [u8; 20]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 20] {
        &self.0
    }
}

/// A 16-byte client order id. Always written lowercase.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cloid([u8; 16]);

impl Cloid {
    pub fn parse(input: &str) -> Result<Self, ValueError> {
        parse_hex(input)
            .map(Self)
            .ok_or_else(|| ValueError::Cloid(input.to_owned()))
    }

    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}

/// `UnsignedDecimal`: a price, size or amount string with redundant leading and trailing zeros
/// dropped (`"0100.500"` becomes `"100.5"`), so the hash does not depend on how it was typed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct WireDecimal(String);

impl WireDecimal {
    pub fn parse(input: &str) -> Result<Self, ValueError> {
        let normalized = normalize_decimal(input);
        if is_plain_decimal(&normalized) {
            Ok(Self(normalized))
        } else {
            Err(ValueError::Decimal(input.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `/^[0-9]+(\.[0-9]+)?$/`
fn is_plain_decimal(value: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    match value.split_once('.') {
        Some((int, frac)) => digits(int) && digits(frac),
        None => digits(value),
    }
}

/// `normalizeDecimalString`: a string that is not a well-formed decimal comes back unchanged.
fn normalize_decimal(value: &str) -> String {
    let (sign, unsigned) = match value.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", value),
    };
    let (int_raw, frac_raw) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let is_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if !is_digits(int_raw) || !is_digits(frac_raw) || (int_raw.is_empty() && frac_raw.is_empty()) {
        return value.to_owned();
    }
    let int = match int_raw.trim_start_matches('0') {
        "" => "0",
        int => int,
    };
    let frac = frac_raw.trim_end_matches('0');
    let body = if frac.is_empty() {
        int.to_owned()
    } else {
        format!("{int}.{frac}")
    };
    if sign == "-" && body != "0" {
        format!("-{body}")
    } else {
        body
    }
}

/// `Percent`: a builder fee cap such as `"0.01%"`, passed through as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct FeeRate(String);

impl FeeRate {
    pub fn parse(input: &str) -> Result<Self, ValueError> {
        match input.strip_suffix('%') {
            Some(number) if is_plain_decimal(number) => Ok(Self(input.to_owned())),
            _ => Err(ValueError::FeeRate(input.to_owned())),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

macro_rules! hex_string_impls {
    ($ty:ident) => {
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_hex(f, &self.0)
            }
        }

        impl fmt::Debug for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_hex(f, &self.0)
            }
        }

        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }
    };
}

hex_string_impls!(Address);
hex_string_impls!(Cloid);

macro_rules! parse_on_deserialize {
    ($($ty:ident),*) => {$(
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let input = String::deserialize(deserializer)?;
                Self::parse(&input).map_err(serde::de::Error::custom)
            }
        }
    )*};
}

parse_on_deserialize!(Address, Cloid, WireDecimal, FeeRate);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_drop_redundant_zeros_like_the_sdk() {
        for (input, expected) in [
            ("00123", "123"),
            ("1.2000", "1.2"),
            (".5", "0.5"),
            ("5.", "5"),
            ("0.0", "0"),
            ("-0.0", "0"),
            ("000", "0"),
            ("0.00001000", "0.00001"),
        ] {
            assert_eq!(
                WireDecimal::parse(input).unwrap().as_str(),
                expected,
                "{input}"
            );
        }
        for input in ["", ".", "-1", "1.2.3", "1e5", " 1", "+1", "0x10", "١"] {
            assert!(WireDecimal::parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn fee_rates_match_the_percent_schema() {
        for input in ["0.01%", "1%", "0.100%"] {
            assert_eq!(FeeRate::parse(input).unwrap().as_str(), input);
        }
        for input in ["0.01", "%", ".1%", "1.%", "-1%", "1 %"] {
            assert!(FeeRate::parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn hex_is_lowercased_and_length_checked() {
        let address = Address::parse("0XABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCD").unwrap();
        assert_eq!(
            address.to_string(),
            "0xabcdefabcdefabcdefabcdefabcdefabcdefabcd"
        );
        assert!(Address::parse("0xabcd").is_err());
        assert!(Address::parse("abcdefabcdefabcdefabcdefabcdefabcdefabcdef").is_err());
        assert!(Cloid::parse("0x0123456789ABCDEF0123456789abcdef").is_ok());
        assert!(Cloid::parse("0x0123").is_err());
    }
}
