//! Market stat math from `apps/terminal/src/domain/market/calculations.ts`, on big.js decimals.

use super::NumInput;
use crate::big::Big;

/// Exponents past this are refused instead of computed digit by digit.
const MAX_EXPONENT: i64 = 100_000;

/// `toBig` in `apps/terminal/src/lib/trade/numbers.ts`.
fn to_big(value: NumInput) -> Option<Big> {
    match value {
        NumInput::Missing => None,
        NumInput::Num(number) => Big::from_f64(number).ok(),
        NumInput::Str(text) => Big::to_big(text),
    }
    .filter(|big| big.exponent().abs() <= MAX_EXPONENT)
}

/// `getPercent`: `part / whole × 100`, 0 when either is missing or `whole` is zero.
pub fn get_percent(part: NumInput, whole: NumInput) -> f64 {
    match (to_big(part), to_big(whole)) {
        (Some(part), Some(whole)) if !whole.is_zero() => part
            .div(&whole)
            .expect("nonzero whole")
            .times(&hundred())
            .to_number(),
        _ => 0.0,
    }
}

/// `getAvgPrice`: `notional / size`.
pub fn get_avg_price(notional: NumInput, size: NumInput) -> Option<f64> {
    let notional = to_big(notional)?;
    let size = to_big(size).filter(|size| !size.is_zero())?;
    Some(notional.div(&size)?.to_number())
}

/// `get24hChange`: percentage points (10 is +10%), not a ratio.
pub fn get_24h_change(prev_day_px: NumInput, mark_px: NumInput) -> Option<f64> {
    let prev = to_big(prev_day_px).filter(|prev| !prev.is_zero())?;
    let mark = to_big(mark_px)?;
    Some(mark.minus(&prev).div(&prev)?.times(&hundred()).to_number())
}

/// `getOiUsd`: open interest × mark price.
pub fn get_oi_usd(open_interest: NumInput, mark_px: NumInput) -> Option<f64> {
    let open_interest = to_big(open_interest)?;
    let mark = to_big(mark_px)?;
    Some(open_interest.times(&mark).to_number())
}

fn hundred() -> Big {
    Big::from_int(100)
}
