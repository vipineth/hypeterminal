//! The number helpers the positions, orders, history, funding and balances tables call. Ports
//! of `apps/terminal/src/lib/trade/numbers.ts` and `domain/market/calculations.ts`.
//!
//! The TS takes `Numeric`; here a number is its `String(n)` and null is `""`.

use crate::big::{Big, InvalidNumber, Rounding};

/// `toNumber`: `None` for text `toBig` refuses and for values past `f64`.
pub fn to_number(value: &str) -> Option<f64> {
    Big::to_big(value)
        .map(|big| big.to_number())
        .filter(|n| n.is_finite())
}

pub fn to_number_or_zero(value: &str) -> f64 {
    to_number(value).unwrap_or(0.0)
}

pub fn is_positive(value: &str) -> bool {
    to_number(value).is_some_and(|n| n > 0.0)
}

/// `floor(value, decimals)`: toward zero at `decimals` places, as a JS number.
pub fn floor(value: &str, decimals: u32) -> Option<f64> {
    let big = Big::to_big(value)?;
    let factor = Big::parse(&format!("1e{decimals}")).expect("power of ten");
    let floored = big
        .times(&factor)
        .round(0, Rounding::Down)
        .div(&factor)
        .expect("nonzero factor");
    Some(floored.to_number())
}

/// `floorToString`: [`floor`] printed with exactly `decimals` places, `"0"` for bad input.
/// `Err` where the TS throws: a value past `f64`, which floors to infinity.
pub fn floor_to_string(value: &str, decimals: u32) -> Result<String, InvalidNumber> {
    match floor(value, decimals) {
        None => Ok("0".into()),
        Some(n) => Ok(Big::from_f64(n)?.to_fixed_dp(decimals)),
    }
}

/// `truncateDecimals`: toward zero at `max_decimals` places, `"0"` for bad input.
pub fn truncate_decimals(value: &str, max_decimals: u32) -> String {
    Big::to_big(value).map_or_else(
        || "0".into(),
        |big| {
            big.round(i64::from(max_decimals), Rounding::Down)
                .to_fixed()
        },
    )
}

/// `limitDecimalInput`: drops typed characters past `max_decimals`, counted in UTF-16 units
/// like JS.
pub fn limit_decimal_input(input: &str, max_decimals: usize) -> String {
    let units: Vec<u16> = input.encode_utf16().collect();
    match units.iter().position(|&unit| unit == u16::from(b'.')) {
        Some(point) if units.len() - point - 1 > max_decimals => {
            String::from_utf16_lossy(&units[..point + max_decimals + 1])
        }
        _ => input.to_owned(),
    }
}

pub fn is_amount_within_balance(amount: &str, available: &str) -> bool {
    let amount = Big::safe(amount);
    amount > Big::zero() && amount <= Big::safe(available)
}

pub fn exceeds_balance(amount: &str, available: &str) -> bool {
    Big::safe(amount) > Big::safe(available)
}

/// `notional / size` as a JS number, `None` for bad input or zero size.
pub fn get_avg_price(notional: &str, size: &str) -> Option<f64> {
    let notional = Big::to_big(notional)?;
    let size = Big::to_big(size)?;
    notional.div(&size).map(|price| price.to_number())
}

/// Reward over risk from the two PnL estimates; `None` unless the stop loses money.
pub fn get_risk_reward_ratio(tp_pnl: Option<f64>, sl_pnl: Option<f64>) -> Option<f64> {
    let (tp_pnl, sl_pnl) = (tp_pnl?, sl_pnl?);
    if sl_pnl.is_nan() || sl_pnl >= 0.0 {
        return None;
    }
    let reward = Big::from_f64(tp_pnl.abs()).ok()?;
    let risk = Big::from_f64(sl_pnl.abs()).ok()?;
    reward.div(&risk).map(|ratio| ratio.to_number())
}
