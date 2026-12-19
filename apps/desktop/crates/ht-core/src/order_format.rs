//! Order price and size strings as Hyperliquid accepts them: on tick, on lot, rounded in the
//! direction that keeps the order honest. Port of `formatPriceForOrder`,
//! `formatTriggerPxForOrder` and `formatSizeForOrder` in `apps/terminal/src/domain/trade/orders.ts`,
//! including the `@nktkas/hyperliquid` `formatPrice`/`formatSize` pass they end with.
//!
//! Rounding runs on [`Big`], so any input the web app formats comes out the same here.

use std::fmt;

use crate::big::{Big, Rounding};
use crate::market::{
    HL_PERP_PRICE_MAX_DECIMALS, HL_SPOT_PRICE_MAX_DECIMALS, Market, MarketKind,
    OUTCOME_PRICE_DECIMALS,
};

pub const HL_PRICE_MAX_SIG_FIGS: u32 = 5;

/// Integer digits past this are refused instead of printed.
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
    let value = parse_positive(price, OrderFormatError::InvalidPrice)?;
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
    let value = parse_positive(price, OrderFormatError::InvalidPrice)?;
    let fires_on_rise = (side == Side::Buy) == (tpsl == TpSl::Sl);
    format_price_on_tick(&value, market, fires_on_rise)
}

/// A size truncated to the market's lot.
pub fn format_size_for_order(size: &str, sz_decimals: u32) -> Result<SizeWire, OrderFormatError> {
    let value = parse_positive(size, OrderFormatError::InvalidSize)?;
    let on_lot = round_dp(&value, sz_decimals, false).ok_or(OrderFormatError::InvalidSize)?;
    Ok(SizeWire(on_lot.to_fixed()))
}

fn clamp_outcome_slippage(value: Big, side: Side) -> Big {
    let tick = OUTCOME_PRICE_DECIMALS as usize;
    match side {
        Side::Buy => value.min(Big::parse(&format!("0.{}", "9".repeat(tick))).expect("constant")),
        Side::Sell => value.max(Big::parse(&format!("1e-{tick}")).expect("constant")),
    }
}

fn format_price_on_tick(
    value: &Big,
    market: PricedMarket,
    rounds_up: bool,
) -> Result<PriceWire, OrderFormatError> {
    if market.kind == MarketKind::Outcome {
        return match round_dp(value, OUTCOME_PRICE_DECIMALS, rounds_up) {
            Some(on_tick) if on_tick < Big::from_int(1) => Ok(PriceWire(on_tick.to_fixed())),
            _ => Err(OrderFormatError::InvalidPrice),
        };
    }
    let decimals = max_price_decimals(market);
    let on_decimals = round_dp(value, decimals, rounds_up).ok_or(OrderFormatError::InvalidPrice)?;
    sdk_format_price(&to_sig_figs(&on_decimals, rounds_up), market)
}

/// `formatPrice` from `@nktkas/hyperliquid/utils`: truncate to the decimal cap, then to five
/// significant figures unless the price is an integer, and refuse zero.
fn sdk_format_price(price: &Big, market: PricedMarket) -> Result<PriceWire, OrderFormatError> {
    let truncated =
        round_dp(price, max_price_decimals(market), false).ok_or(OrderFormatError::InvalidPrice)?;
    Ok(PriceWire(to_sig_figs(&truncated, false).to_fixed()))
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

/// big.js's grammar after `trim()`. Anything else, zero or a negative number is `not_positive`.
fn parse_positive(input: &str, not_positive: OrderFormatError) -> Result<Big, OrderFormatError> {
    let value = Big::to_big(input)
        .filter(|value| *value > Big::zero())
        .ok_or(not_positive)?;
    if value.exponent() + 1 > MAX_INTEGER_DIGITS {
        return Err(OrderFormatError::OutOfRange);
    }
    Ok(value)
}

fn rounding(up: bool) -> Rounding {
    if up { Rounding::Up } else { Rounding::Down }
}

/// Big's `round(dp, roundDown | roundUp)`. `None` when the result is zero.
fn round_dp(value: &Big, dp: u32, up: bool) -> Option<Big> {
    Some(value.round(i64::from(dp), rounding(up))).filter(|on_tick| !on_tick.is_zero())
}

/// Big's `prec(5, mode)`, skipped for integers as both the web app and the SDK do.
fn to_sig_figs(value: &Big, up: bool) -> Big {
    if value.round(0, Rounding::Down) == *value {
        return value.clone();
    }
    value.prec(i64::from(HL_PRICE_MAX_SIG_FIGS), rounding(up))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Result<String, OrderFormatError> {
        parse_positive(input, OrderFormatError::InvalidPrice).map(|value| value.to_fixed())
    }

    fn round(input: &str, dp: u32, up: bool) -> Option<String> {
        round_dp(
            &parse_positive(input, OrderFormatError::InvalidPrice).unwrap(),
            dp,
            up,
        )
        .map(|value| value.to_fixed())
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
