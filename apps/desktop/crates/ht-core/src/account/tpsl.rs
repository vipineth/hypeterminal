//! Take-profit and stop-loss prices, PnL estimates and trigger checks. Port of
//! `apps/terminal/src/lib/trade/tpsl.ts`.
//!
//! The TS takes `Numeric` (string, number or null); here a number is its `String(n)` and null is
//! `""`, which `toBig` reads the same way.

use serde::Serialize;

use crate::big::{
    Big, InvalidNumber, Rounding, js_math_round, js_number_string, js_number_to_fixed,
};
use crate::market::MarketKind;
use crate::order_format::{
    OrderFormatError, PriceRounding, PricedMarket, Side, TpSl, format_price_for_order,
    format_trigger_px_for_order,
};

fn opposite(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

fn percent_price(reference: &str, percent: &str, decimals: u32, up: bool) -> Option<String> {
    let reference = Big::safe(reference);
    let percent = Big::safe(percent);
    if reference.le(&Big::zero()) || percent.le(&Big::zero()) {
        return None;
    }
    let delta = reference
        .times(&percent)
        .div(&Big::parse("100").expect("constant"))
        .expect("nonzero divisor");
    let price = if up {
        reference.plus(&delta)
    } else {
        reference.minus(&delta)
    };
    Some(price.to_fixed_dp(decimals))
}

/// `reference ± percent%`, up for a long's take profit.
pub fn calculate_tp_price(
    reference_price: &str,
    side: Side,
    tp_percent: &str,
    decimals: u32,
) -> Option<String> {
    percent_price(reference_price, tp_percent, decimals, side == Side::Buy)
}

pub fn calculate_sl_price(
    reference_price: &str,
    side: Side,
    sl_percent: &str,
    decimals: u32,
) -> Option<String> {
    percent_price(reference_price, sl_percent, decimals, side == Side::Sell)
}

/// PnL of `size` moving from `reference_price` to `target_price`, as a JS number.
pub fn calculate_estimated_pnl(
    reference_price: &str,
    side: Side,
    size: &str,
    target_price: &str,
) -> Option<f64> {
    let reference = Big::safe(reference_price);
    let target = Big::safe(target_price);
    let size = Big::safe(size);
    if reference.le(&Big::zero()) || target.le(&Big::zero()) || size.le(&Big::zero()) {
        return None;
    }
    let pnl = target.minus(&reference).times(&size).to_number();
    Some(if side == Side::Buy { pnl } else { -pnl })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TriggerVerdict {
    Uncrossed,
    Crossed,
    Invalid,
}

fn perp_market(sz_decimals: u32) -> PricedMarket {
    PricedMarket {
        kind: MarketKind::Perp,
        sz_decimals,
    }
}

/// Whether a TP/SL on a `side` position would fire at once. `Err` where the TS throws: a
/// malformed `reference_px`, or a trigger too long to format.
pub fn check_trigger(
    trigger_px: &str,
    reference_px: &str,
    side: Side,
    tpsl: TpSl,
    sz_decimals: u32,
) -> Result<TriggerVerdict, InvalidNumber> {
    let close_side = opposite(side);
    let fires_on_rise = (close_side == Side::Buy) == (tpsl == TpSl::Sl);
    let wire =
        match format_trigger_px_for_order(trigger_px, perp_market(sz_decimals), close_side, tpsl) {
            Ok(wire) => wire,
            Err(OrderFormatError::OutOfRange) => return Err(InvalidNumber),
            Err(_) => return Ok(TriggerVerdict::Invalid),
        };
    let wire = Big::parse(wire.as_str())?;
    let reference = Big::parse(reference_px)?;
    let uncrossed = if fires_on_rise {
        wire.gt(&reference)
    } else {
        wire.lt(&reference)
    };
    Ok(if uncrossed {
        TriggerVerdict::Uncrossed
    } else {
        TriggerVerdict::Crossed
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TriggerReferenceSource {
    Mark,
    Limit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryTriggerReference {
    pub px: String,
    pub source: TriggerReferenceSource,
}

/// The price an entry's TP/SL is checked against: the limit when it fills before the mark,
/// else the mark. `Err` where the TS throws: a malformed `mark_px` next to a valid limit.
pub fn get_entry_trigger_reference(
    side: Side,
    limit_price_input: Option<&str>,
    mark_px: &str,
    sz_decimals: u32,
) -> Result<EntryTriggerReference, InvalidNumber> {
    let mark = || EntryTriggerReference {
        px: mark_px.into(),
        source: TriggerReferenceSource::Mark,
    };
    let wire_limit = match limit_price_input.map(|input| {
        format_price_for_order(
            input,
            perp_market(sz_decimals),
            side,
            PriceRounding::Passive,
        )
    }) {
        None | Some(Err(OrderFormatError::InvalidPrice | OrderFormatError::InvalidSize)) => {
            return Ok(mark());
        }
        Some(Err(OrderFormatError::OutOfRange)) => return Err(InvalidNumber),
        Some(Ok(wire)) => wire,
    };
    let limit = Big::parse(wire_limit.as_str())?;
    let mark_big = Big::parse(mark_px)?;
    let limit_fills_first = match side {
        Side::Buy => limit.lt(&mark_big),
        Side::Sell => limit.gt(&mark_big),
    };
    Ok(if limit_fills_first {
        EntryTriggerReference {
            px: wire_limit.as_str().into(),
            source: TriggerReferenceSource::Limit,
        }
    } else {
        mark()
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskRewardDisplay {
    pub risk: f64,
    pub reward: f64,
    pub label: String,
    pub is_favorable: bool,
}

/// `1:2.5` for a reward-heavy ratio, `2.5:1` for a risk-heavy one.
pub fn format_risk_reward_ratio(ratio: &str) -> Option<RiskRewardDisplay> {
    let ratio = Big::to_big(ratio).filter(|ratio| ratio.gt(&Big::zero()))?;
    let is_favorable = ratio.to_number() >= 1.0;
    let one_place = |value: &Big| {
        let rounded = value.round(1, Rounding::HalfUp).to_number();
        let whole = js_math_round(rounded);
        let text = if rounded == whole {
            js_number_string(whole)
        } else {
            js_number_to_fixed(rounded, 1)
        };
        (rounded, text)
    };
    if is_favorable {
        let (reward, text) = one_place(&ratio);
        return Some(RiskRewardDisplay {
            risk: 1.0,
            reward,
            label: format!("1:{text}"),
            is_favorable,
        });
    }
    let inverted = Big::parse("1")
        .expect("constant")
        .div(&ratio)
        .expect("positive divisor");
    let (risk, text) = one_place(&inverted);
    Some(RiskRewardDisplay {
        risk,
        reward: 1.0,
        label: format!("{text}:1"),
        is_favorable,
    })
}
