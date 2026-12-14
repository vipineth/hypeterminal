//! Order value, margin, fee and a rough liquidation price for the order form. Port of
//! `apps/terminal/src/domain/trade/order/metrics.ts`. Inputs and outputs are JS numbers.

use serde::Serialize;

use super::big::{Big, InvalidNumber};
use crate::order_format::Side;

/// `LIQUIDATION_BUFFER_FACTOR`: the share of `price / leverage` an estimate moves.
const LIQUIDATION_BUFFER_FACTOR: f64 = 0.9;
/// `LIQ_WARNING_THRESHOLD`: distance ratio below which the estimate is flagged.
const LIQ_WARNING_THRESHOLD: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderMetrics {
    pub order_value: f64,
    pub margin_required: f64,
    pub estimated_fee: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiquidationInfo {
    pub liq_price: Option<f64>,
    pub liq_warning: bool,
}

/// `toBig(number)`: `None` for NaN and infinities.
fn finite(n: f64) -> Option<Big> {
    Big::from_f64(n).ok()
}

/// `Err` where the TS throws: a non-finite fee rate or leverage, or a value past `f64`.
pub fn get_order_metrics(
    size_value: f64,
    price: f64,
    leverage: Option<f64>,
    fee_rate: f64,
) -> Result<OrderMetrics, InvalidNumber> {
    let order_value = match (finite(size_value), finite(price)) {
        (Some(sz), Some(px)) => sz.times(&px).to_number(),
        _ => 0.0,
    };
    let estimated_fee = Big::from_f64(order_value)?
        .times(&Big::from_f64(fee_rate)?)
        .to_number();
    let margin_required = match leverage {
        Some(leverage) if leverage != 0.0 && !leverage.is_nan() => Big::from_f64(order_value)?
            .div(&Big::from_f64(leverage)?)
            .ok_or(InvalidNumber)?
            .to_number(),
        _ => 0.0,
    };
    Ok(OrderMetrics {
        order_value,
        margin_required,
        estimated_fee,
    })
}

/// `Err` where the TS throws: a liquidation estimate past `f64`.
pub fn get_liquidation_info(
    price: f64,
    size_value: f64,
    leverage: Option<f64>,
    side: Side,
) -> Result<LiquidationInfo, InvalidNumber> {
    let none = LiquidationInfo {
        liq_price: None,
        liq_warning: false,
    };
    let (Some(px), Some(lev)) = (finite(price), leverage.and_then(finite)) else {
        return Ok(none);
    };
    if size_value == 0.0 || size_value.is_nan() || px.le(&Big::zero()) || lev.le(&Big::zero()) {
        return Ok(none);
    }
    let buffer = px
        .div(&lev)
        .ok_or(InvalidNumber)?
        .times(&Big::from_f64(LIQUIDATION_BUFFER_FACTOR)?);
    let liq_price = match side {
        Side::Buy => px.minus(&buffer),
        Side::Sell => px.plus(&buffer),
    }
    .to_number();
    let price_diff = (liq_price - price).abs();
    let liq_warning = Big::from_f64(price_diff)?
        .div(&Big::from_f64(price)?)
        .ok_or(InvalidNumber)?
        .lt(&Big::from_f64(LIQ_WARNING_THRESHOLD)?);
    Ok(LiquidationInfo {
        liq_price: Some(liq_price),
        liq_warning,
    })
}
