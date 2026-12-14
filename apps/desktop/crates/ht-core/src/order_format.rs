//! Order price and size strings as Hyperliquid accepts them: on tick, on lot, rounded in the
//! direction that keeps the order honest. Port of `formatPriceForOrder`,
//! `formatTriggerPxForOrder` and `formatSizeForOrder` in `apps/terminal/src/domain/trade/orders.ts`,
//! including the `@nktkas/hyperliquid` `formatPrice`/`formatSize` pass they end with.
//!
//! Rounding is exact on the input's own digits, like big.js, so any input the web app formats
//! comes out the same here.

use std::cmp::Ordering;
use std::fmt;

use crate::js;
use crate::market::{
    HL_PERP_PRICE_MAX_DECIMALS, HL_SPOT_PRICE_MAX_DECIMALS, Market, MarketKind,
    OUTCOME_PRICE_DECIMALS,
};

pub const HL_PRICE_MAX_SIG_FIGS: u32 = 5;

const MAX_INTEGER_DIGITS: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

/// Passive prices round away from the touch; aggressive ones round through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceRounding {
    Passive,
    Aggressive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TpSl {
    Tp,
    Sl,
}

/// What a price rule needs to know about a market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PricedMarket {
    pub kind: MarketKind,
    pub sz_decimals: u32,
}

impl From<&Market> for PricedMarket {
    fn from(market: &Market) -> Self {
        Self {
            kind: market.kind(),
            sz_decimals: market.sz_decimals(),
        }
    }
}

/// The `p` or `triggerPx` string of an order. Only this module mints one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PriceWire(String);

/// The `s` string of an order. Only this module mints one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SizeWire(String);

impl PriceWire {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl SizeWire {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PriceWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for SizeWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderFormatError {
    InvalidPrice,
    InvalidSize,
    /// More than a million integer digits. Too long to build the string; the web app throws a
    /// `RangeError` somewhere past that.
    OutOfRange,
}

impl fmt::Display for OrderFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPrice => "Order price is not a valid tick for this market",
            Self::InvalidSize => "Order size is below one lot",
            Self::OutOfRange => "Order number is too large",
        })
    }
}

impl std::error::Error for OrderFormatError {}

/// A limit price. Passive buys and aggressive sells round down; the other two round up.
/// Aggressive outcome prices clamp into the open interval (0, 1) first.
pub fn format_price_for_order(
    price: &str,
    market: PricedMarket,
    side: Side,
    rounding: PriceRounding,
) -> Result<PriceWire, OrderFormatError> {
    let value = Positive::parse(price, OrderFormatError::InvalidPrice)?;
    let aggressive = rounding == PriceRounding::Aggressive;
    let limit = if market.kind == MarketKind::Outcome && aggressive {
        clamp_outcome_slippage(value, side)
    } else {
        value
    };
    format_price_on_tick(&limit, market, (side == Side::Buy) == aggressive)
}

/// A trigger price, rounded toward the side it fires from.
pub fn format_trigger_px_for_order(
    price: &str,
    market: PricedMarket,
    side: Side,
    tpsl: TpSl,
) -> Result<PriceWire, OrderFormatError> {
    let value = Positive::parse(price, OrderFormatError::InvalidPrice)?;
    let fires_on_rise = (side == Side::Buy) == (tpsl == TpSl::Sl);
    format_price_on_tick(&value, market, fires_on_rise)
}

/// A size truncated to the market's lot.
pub fn format_size_for_order(size: &str, sz_decimals: u32) -> Result<SizeWire, OrderFormatError> {
    let value = Positive::parse(size, OrderFormatError::InvalidSize)?;
    let on_lot = value
        .round_dp(sz_decimals, false)
        .ok_or(OrderFormatError::InvalidSize)?;
    Ok(SizeWire(on_lot.to_plain()))
}

fn clamp_outcome_slippage(value: Positive, side: Side) -> Positive {
    let tick = OUTCOME_PRICE_DECIMALS as usize;
    let power = -i64::from(OUTCOME_PRICE_DECIMALS);
    match side {
        Side::Buy => value.min(Positive {
            digits: vec![9; tick],
            power,
        }),
        Side::Sell => value.max(Positive {
            digits: vec![1],
            power,
        }),
    }
}

fn format_price_on_tick(
    value: &Positive,
    market: PricedMarket,
    rounds_up: bool,
) -> Result<PriceWire, OrderFormatError> {
    if market.kind == MarketKind::Outcome {
        return match value.round_dp(OUTCOME_PRICE_DECIMALS, rounds_up) {
            Some(on_tick) if on_tick.integer_digits() <= 0 => Ok(PriceWire(on_tick.to_plain())),
            _ => Err(OrderFormatError::InvalidPrice),
        };
    }
    let decimals = max_price_decimals(market);
    let on_decimals = value
        .round_dp(decimals, rounds_up)
        .ok_or(OrderFormatError::InvalidPrice)?;
    sdk_format_price(&on_decimals.to_sig_figs(rounds_up), market)
}

/// `formatPrice` from `@nktkas/hyperliquid/utils`: truncate to the decimal cap, then to five
/// significant figures unless the price is an integer, and refuse zero.
fn sdk_format_price(price: &Positive, market: PricedMarket) -> Result<PriceWire, OrderFormatError> {
    let truncated = price
        .round_dp(max_price_decimals(market), false)
        .ok_or(OrderFormatError::InvalidPrice)?;
    Ok(PriceWire(truncated.to_sig_figs(false).to_plain()))
}

/// `maxDecimals - szDecimals`, never below zero.
fn max_price_decimals(market: PricedMarket) -> u32 {
    let max = if market.kind == MarketKind::Spot {
        HL_SPOT_PRICE_MAX_DECIMALS
    } else {
        HL_PERP_PRICE_MAX_DECIMALS
    };
    max.saturating_sub(market.sz_decimals)
}

/// A positive decimal, exactly: `digits * 10^power`, with no leading or trailing zero digits.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Positive {
    digits: Vec<u8>,
    power: i64,
}

impl Positive {
    /// big.js's grammar after `trim()`: `-?(\d+(\.\d*)?|\.\d+)(e[+-]?\d+)?`, case-insensitive.
    /// Anything else, zero or a negative number is `not_positive`.
    fn parse(input: &str, not_positive: OrderFormatError) -> Result<Self, OrderFormatError> {
        let text = js::trim(input);
        if text.starts_with('-') {
            return Err(not_positive);
        }
        let (mantissa, exponent) = match text.find(['e', 'E']) {
            Some(at) => (&text[..at], Some(&text[at + 1..])),
            None => (text, None),
        };
        let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let is_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        if !is_digits(int) || !is_digits(frac) || (int.is_empty() && frac.is_empty()) {
            return Err(not_positive);
        }
        let exponent = match exponent {
            None => 0,
            Some(exponent) => {
                let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
                if digits.is_empty() || !is_digits(digits) {
                    return Err(not_positive);
                }
                // Far past any representable string either way; stay clear of overflow.
                let limit = i64::MAX / 4;
                exponent.parse::<i64>().map_or(
                    if exponent.starts_with('-') {
                        -limit
                    } else {
                        limit
                    },
                    |e| e.clamp(-limit, limit),
                )
            }
        };
        let digits = int.bytes().chain(frac.bytes()).map(|b| b - b'0').collect();
        let value = Self::new(digits, exponent - frac.len() as i64).ok_or(not_positive)?;
        if value.integer_digits() > MAX_INTEGER_DIGITS {
            return Err(OrderFormatError::OutOfRange);
        }
        Ok(value)
    }

    /// Strips zero digits from both ends. `None` when nothing but zeros is left.
    fn new(mut digits: Vec<u8>, mut power: i64) -> Option<Self> {
        while digits.last() == Some(&0) {
            digits.pop();
            power += 1;
        }
        let leading = digits.iter().take_while(|&&d| d == 0).count();
        digits.drain(..leading);
        (!digits.is_empty()).then_some(Self { digits, power })
    }

    /// Digits left of the decimal point; zero or less below 1.
    fn integer_digits(&self) -> i64 {
        self.digits.len() as i64 + self.power
    }

    /// Drops every digit below `10^lowest`. Anything dropped is nonzero (no trailing zeros), so
    /// rounding up always adds one unit at `10^lowest`. `None` when the result is zero.
    fn cut_below(&self, lowest: i64, up: bool) -> Option<Self> {
        if self.power >= lowest {
            return Some(self.clone());
        }
        let cut = usize::try_from(lowest - self.power).unwrap_or(usize::MAX);
        let mut kept = self.digits[..self.digits.len().saturating_sub(cut)].to_vec();
        if up {
            // Add one at 10^lowest: the last non-9 digit absorbs it and the 9s after it become
            // trailing zeros; all 9s carry into a new leading 1.
            let len = kept.len() as i64;
            return match kept.iter().rposition(|&d| d != 9) {
                Some(at) => {
                    kept[at] += 1;
                    kept.truncate(at + 1);
                    Self::new(kept, lowest + len - (at as i64 + 1))
                }
                None => Self::new(vec![1], lowest + len),
            };
        }
        Self::new(kept, lowest)
    }

    /// Big's `round(dp, roundDown | roundUp)`.
    fn round_dp(&self, dp: u32, up: bool) -> Option<Self> {
        self.cut_below(-i64::from(dp), up)
    }

    /// Big's `prec(5, mode)`, skipped for integers as both the web app and the SDK do.
    fn to_sig_figs(&self, up: bool) -> Self {
        let extra = self
            .digits
            .len()
            .saturating_sub(HL_PRICE_MAX_SIG_FIGS as usize);
        if self.power >= 0 || extra == 0 {
            return self.clone();
        }
        self.cut_below(self.power + extra as i64, up)
            .expect("keeps five nonzero-leading digits")
    }

    /// Plain notation, like `Big#toFixed()` and `Decimal#toFixed()` with no argument.
    fn to_plain(&self) -> String {
        let digits: String = self.digits.iter().map(|&d| char::from(b'0' + d)).collect();
        let decimals = usize::try_from(-self.power).unwrap_or(0);
        if self.power >= 0 {
            digits + &"0".repeat(self.power as usize)
        } else if digits.len() > decimals {
            let (int, frac) = digits.split_at(digits.len() - decimals);
            format!("{int}.{frac}")
        } else {
            format!("0.{}{digits}", "0".repeat(decimals - digits.len()))
        }
    }
}

impl Ord for Positive {
    fn cmp(&self, other: &Self) -> Ordering {
        self.integer_digits()
            .cmp(&other.integer_digits())
            .then_with(|| self.digits.cmp(&other.digits))
    }
}

impl PartialOrd for Positive {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Result<String, OrderFormatError> {
        Positive::parse(input, OrderFormatError::InvalidPrice).map(|value| value.to_plain())
    }

    fn round(input: &str, dp: u32, up: bool) -> Option<String> {
        Positive::parse(input, OrderFormatError::InvalidPrice)
            .unwrap()
            .round_dp(dp, up)
            .map(|value| value.to_plain())
    }

    #[test]
    fn parses_big_js_grammar() {
        assert_eq!(parse(" 42.5 ").unwrap(), "42.5");
        assert_eq!(parse("4.2e3").unwrap(), "4200");
        assert_eq!(parse("4.2E-3").unwrap(), "0.0042");
        assert_eq!(parse(".5").unwrap(), "0.5");
        assert_eq!(parse("5.").unwrap(), "5");
        assert_eq!(parse("000123.4500").unwrap(), "123.45");
        assert_eq!(parse("1e-30").unwrap(), format!("0.{}1", "0".repeat(29)));
        for invalid in [
            "", " ", "-1", "0", "-0", "0e5", "+5", "1e", "e5", "1_000", "0x10", "NaN", "Infinity",
            "1,5", ".", "1.2.3",
        ] {
            assert_eq!(
                parse(invalid),
                Err(OrderFormatError::InvalidPrice),
                "{invalid:?}"
            );
        }
    }

    #[test]
    fn rounds_exactly_with_carries() {
        assert_eq!(round("9.999", 2, true).as_deref(), Some("10"));
        assert_eq!(round("9.999", 2, false).as_deref(), Some("9.99"));
        assert_eq!(round("0.001", 2, false), None);
        assert_eq!(round("0.001", 2, true).as_deref(), Some("0.01"));
        assert_eq!(
            round("1e-99999999999999999999", 3, true).as_deref(),
            Some("0.001")
        );
        assert_eq!(round("1.5", 0, true).as_deref(), Some("2"));
    }

    #[test]
    fn refuses_strings_too_long_to_build() {
        assert_eq!(parse("1e999999").map(|s| s.len()), Ok(1_000_000));
        assert_eq!(parse("1e1000000"), Err(OrderFormatError::OutOfRange));
        assert_eq!(
            parse("1e99999999999999999999"),
            Err(OrderFormatError::OutOfRange)
        );
    }
}
