//! The order ticket's size field: a quote amount to base size, and the size-slider percent to a
//! size in the ticket's unit. Port of `getSizeFromInput` and `getSizeForPercent` in
//! `apps/terminal/src/domain/trade/order/size.ts`, including where they go through doubles.

use super::{PlanError, div};
use crate::big::{Big, Rounding};
use crate::order_format::Side;

pub const QUOTE_SIZE_DECIMALS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeMode {
    Base,
    Quote,
}

/// `new Big(number)`, which throws on NaN and the infinities.
fn big(value: f64) -> Result<Big, PlanError> {
    Big::from_f64(value).map_err(|_| PlanError::InvalidNumber)
}

/// `getSizeFromInput`: the base size a typed amount stands for, `"0"` when there is none. Quote
/// amounts divide by the price and truncate to the lot.
pub fn size_from_input(
    size_input: &str,
    mode: SizeMode,
    price: f64,
    sz_decimals: u32,
) -> Result<String, PlanError> {
    let Some(input) = super::to_big(size_input)?.filter(|input| input > &Big::zero()) else {
        return Ok("0".into());
    };
    if mode == SizeMode::Base {
        return Ok(input.to_fixed());
    }
    let Some(px) = Big::from_f64(price).ok().filter(|px| px > &Big::zero()) else {
        return Ok("0".into());
    };
    Ok(div(&input, &px, Rounding::HalfUp)?
        .round(i64::from(sz_decimals), Rounding::Down)
        .to_fixed())
}

/// What the account holds on a spot pair, as numbers like the web's `SpotBalanceData`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotBalance {
    pub base_available: f64,
    pub quote_available: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PercentInput {
    pub pct: f64,
    pub is_spot: bool,
    pub side: Side,
    pub mode: SizeMode,
    pub price: f64,
    pub max_size: f64,
    pub spot_balance: SpotBalance,
    pub sz_decimals: u32,
}

/// `getSizeForPercent`: the size-field text for a slider position. Empty when there is nothing to
/// size against.
pub fn size_for_percent(input: &PercentInput) -> Result<String, PlanError> {
    let pct = div(&big(input.pct)?, &Big::from_int(100), Rounding::HalfUp)?;
    let quote_mode = input.mode == SizeMode::Quote;
    if input.is_spot {
        let balance = input.spot_balance;
        return match (input.side, quote_mode) {
            (Side::Buy, true) => Ok(big(balance.quote_available)?
                .times(&pct)
                .round(i64::from(QUOTE_SIZE_DECIMALS), Rounding::Down)
                .to_fixed_dp(QUOTE_SIZE_DECIMALS)),
            (Side::Buy, false) => Ok(format_size_value(
                big(input.max_size)?.times(&pct).to_number(),
                input.sz_decimals,
            )),
            (Side::Sell, true) => {
                if input.price <= 0.0 {
                    return Ok(String::new());
                }
                let lots = big(balance.base_available)?
                    .times(&pct)
                    .round(i64::from(input.sz_decimals), Rounding::Down);
                quote_size_for_percent(&lots, input.price, input.sz_decimals)
            }
            (Side::Sell, false) => Ok(format_size_value(
                big(balance.base_available)?.times(&pct).to_number(),
                input.sz_decimals,
            )),
        };
    }
    if input.max_size <= 0.0 {
        return Ok(String::new());
    }
    let size = big(input.max_size)?.times(&pct);
    if quote_mode {
        if input.price <= 0.0 {
            return Ok(String::new());
        }
        let lots = size.round(i64::from(input.sz_decimals), Rounding::Down);
        return quote_size_for_percent(&lots, input.price, input.sz_decimals);
    }
    Ok(format_size_value(size.to_number(), input.sz_decimals))
}

/// `getSizeValueForModeToggle`: the size field's text after switching units. Base sizes become
/// the quote amount that converts back exactly, or nothing when none does.
pub fn size_for_mode_toggle(
    size_value: f64,
    mode: SizeMode,
    price: f64,
    sz_decimals: u32,
) -> Result<String, PlanError> {
    if size_value <= 0.0 || price <= 0.0 {
        return Ok(String::new());
    }
    match mode {
        SizeMode::Base => {
            Ok(quote_size_for_lots(&big(size_value)?, price, sz_decimals)?.unwrap_or_default())
        }
        SizeMode::Quote => Ok(format_size_value(size_value, sz_decimals)),
    }
}

/// The quote amount, rounded up to cents, that converts back to exactly `lots`; `None` when no
/// such amount exists.
fn quote_size_for_lots(
    lots: &Big,
    price: f64,
    sz_decimals: u32,
) -> Result<Option<String>, PlanError> {
    let quote = lots
        .times(&big(price)?)
        .round(i64::from(QUOTE_SIZE_DECIMALS), Rounding::Up)
        .to_fixed_dp(QUOTE_SIZE_DECIMALS);
    let back: f64 = size_from_input(&quote, SizeMode::Quote, price, sz_decimals)?
        .parse()
        .expect("sizes are plain decimals");
    Ok((*lots == big(back)?).then_some(quote))
}

fn quote_size_for_percent(lots: &Big, price: f64, sz_decimals: u32) -> Result<String, PlanError> {
    match quote_size_for_lots(lots, price, sz_decimals)? {
        Some(quote) => Ok(quote),
        None => Ok(lots
            .times(&big(price)?)
            .round(i64::from(QUOTE_SIZE_DECIMALS), Rounding::Down)
            .to_fixed_dp(QUOTE_SIZE_DECIMALS)),
    }
}

/// `formatSizeValue`: truncated to `decimals`, `"0"` for nothing.
fn format_size_value(value: f64, decimals: u32) -> String {
    if !value.is_finite() || value <= 0.0 {
        return "0".into();
    }
    Big::from_f64(value)
        .expect("finite")
        .round(i64::from(decimals), Rounding::Down)
        .to_fixed()
}
