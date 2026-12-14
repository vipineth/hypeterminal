//! Market stat math from `apps/terminal/src/domain/market/calculations.ts`, on big.js decimals.

use super::NumInput;
use super::big::Big;

/// `getPercent`: `part / whole × 100`, 0 when either is missing or `whole` is zero.
pub fn get_percent(part: NumInput, whole: NumInput) -> f64 {
    match (Big::from_input(part), Big::from_input(whole)) {
        (Some(part), Some(whole)) if !whole.is_zero() => {
            part.div(&whole).times(&hundred()).to_number()
        }
        _ => 0.0,
    }
}

/// `getAvgPrice`: `notional / size`.
pub fn get_avg_price(notional: NumInput, size: NumInput) -> Option<f64> {
    let notional = Big::from_input(notional)?;
    let size = Big::from_input(size).filter(|size| !size.is_zero())?;
    Some(notional.div(&size).to_number())
}

/// `get24hChange`: percentage points (10 is +10%), not a ratio.
pub fn get_24h_change(prev_day_px: NumInput, mark_px: NumInput) -> Option<f64> {
    let prev = Big::from_input(prev_day_px).filter(|prev| !prev.is_zero())?;
    let mark = Big::from_input(mark_px)?;
    Some(mark.minus(&prev).div(&prev).times(&hundred()).to_number())
}

/// `getOiUsd`: open interest × mark price.
pub fn get_oi_usd(open_interest: NumInput, mark_px: NumInput) -> Option<f64> {
    let open_interest = Big::from_input(open_interest)?;
    let mark = Big::from_input(mark_px)?;
    Some(open_interest.times(&mark).to_number())
}

fn hundred() -> Big {
    Big::from_input(NumInput::Num(100.0)).expect("100 is a number")
}
