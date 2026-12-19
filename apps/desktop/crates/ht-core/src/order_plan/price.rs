//! Prices the order ticket shows before a plan exists. Port of `getOrderPrice` and
//! `getMarketPrice` in `apps/terminal/src/domain/trade/order/price.ts`.

use super::{PlanError, div, to_big};
use crate::big::{Big, Rounding};
use crate::js;
use crate::order_format::Side;

/// The web's `ORDER_TYPES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderType {
    Market,
    Limit,
    StopMarket,
    StopLimit,
    TakeProfitMarket,
    TakeProfitLimit,
    Twap,
    Scale,
}

/// The predicates and labels of `apps/terminal/src/lib/trade/order-types.ts`.
impl OrderType {
    pub fn is_stop(self) -> bool {
        matches!(self, Self::StopMarket | Self::StopLimit)
    }

    pub fn is_take_profit(self) -> bool {
        matches!(self, Self::TakeProfitMarket | Self::TakeProfitLimit)
    }

    pub fn is_trigger(self) -> bool {
        self.is_stop() || self.is_take_profit()
    }

    pub fn is_scale(self) -> bool {
        self == Self::Scale
    }

    pub fn is_twap(self) -> bool {
        self == Self::Twap
    }

    pub fn uses_limit_price(self) -> bool {
        matches!(self, Self::Limit | Self::StopLimit | Self::TakeProfitLimit)
    }

    pub fn uses_trigger_price(self) -> bool {
        self.is_trigger()
    }

    pub fn can_use_tp_sl(self) -> bool {
        matches!(self, Self::Market | Self::Limit)
    }

    pub fn is_taker(self) -> bool {
        matches!(
            self,
            Self::Market | Self::StopMarket | Self::TakeProfitMarket | Self::Twap
        )
    }

    pub fn is_market_execution(self) -> bool {
        matches!(
            self,
            Self::Market | Self::StopMarket | Self::TakeProfitMarket
        )
    }

    /// `getAdvancedOrderTypeLabel`; `None` for market and limit, which are not advanced.
    pub fn advanced_label(self) -> Option<&'static str> {
        match self {
            Self::Market | Self::Limit => None,
            Self::StopMarket => Some("Stop Market"),
            Self::StopLimit => Some("Stop Limit"),
            Self::TakeProfitMarket => Some("Take Profit Market"),
            Self::TakeProfitLimit => Some("Take Profit Limit"),
            Self::Twap => Some("TWAP"),
            Self::Scale => Some("Scale"),
        }
    }
}

fn bps_fraction(slippage_bps: f64) -> Result<Option<Big>, PlanError> {
    Big::from_f64(slippage_bps)
        .ok()
        .map(|bps| div(&bps, &Big::from_int(10_000), Rounding::HalfUp))
        .transpose()
}

/// `getMarketPrice`: the mark moved by the slippage against the taker. No mark gives `""`; a
/// slippage that is not finite gives the mark itself.
pub fn market_price(side: Side, mark_px: &str, slippage_bps: f64) -> Result<String, PlanError> {
    let px = to_big(mark_px)?;
    let slip = bps_fraction(slippage_bps)?;
    let (Some(px), Some(slip)) = (px.as_ref(), slip) else {
        return Ok(px.map(|px| px.to_fixed()).unwrap_or_default());
    };
    let one = Big::from_int(1);
    let factor = match side {
        Side::Buy => one.plus(&slip),
        Side::Sell => one.minus(&slip),
    };
    Ok(px.times(&factor).to_fixed())
}

/// `toBig(value)?.toNumber()`. Past the exponent range big.js still parses, and the double
/// overflows or underflows the same way.
fn to_number(value: &str) -> Option<f64> {
    match to_big(value) {
        Ok(big) => big.map(|big| big.to_number()),
        Err(_) => js::trim(value).parse().ok(),
    }
}

fn to_positive(value: &str) -> Result<Option<Big>, PlanError> {
    Ok(to_big(value)?.filter(|big| big > &Big::zero()))
}

/// `getOrderPrice`: the price the ticket sizes and values an order at.
pub fn order_price(
    order_type: OrderType,
    mark_px: f64,
    limit_price: &str,
    trigger_price: &str,
    scale_start: &str,
    scale_end: &str,
) -> Result<f64, PlanError> {
    Ok(match order_type {
        OrderType::Market | OrderType::Twap => mark_px,
        OrderType::StopMarket | OrderType::TakeProfitMarket => {
            to_number(trigger_price).unwrap_or(0.0)
        }
        OrderType::StopLimit | OrderType::TakeProfitLimit | OrderType::Limit => {
            to_number(limit_price).unwrap_or(0.0)
        }
        OrderType::Scale => match (to_positive(scale_start)?, to_positive(scale_end)?) {
            (Some(start), Some(end)) => {
                div(&start.plus(&end), &Big::from_int(2), Rounding::HalfUp)?.to_number()
            }
            (Some(start), None) => start.to_number(),
            (None, _) => to_number(scale_end).unwrap_or(0.0),
        },
    })
}
