//! Open order classification for the orders table and chart lines. Port of
//! `apps/terminal/src/lib/trade/open-orders.ts` and `lib/trade/order-history-status.ts`.

use serde::Serialize;

use crate::big::Big;
use crate::market::MarketModel;
use crate::wire_account::FrontendOpenOrder;

/// `OPEN_ORDER_TYPE_PREFIXES`.
const TAKE_PROFIT_PREFIX: &str = "Take Profit";
const STOP_PREFIX: &str = "Stop";

pub fn is_take_profit_order(order: &FrontendOpenOrder) -> bool {
    order.order_type.starts_with(TAKE_PROFIT_PREFIX)
}

pub fn is_stop_order(order: &FrontendOpenOrder) -> bool {
    order.order_type.starts_with(STOP_PREFIX)
}

pub fn is_market_trigger_order(order: &FrontendOpenOrder) -> bool {
    order.is_trigger && order.order_type.ends_with("Market")
}

/// A position TP/SL with no size of its own closes the whole position.
pub fn is_close_position_order(order: &FrontendOpenOrder) -> bool {
    order.is_position_tpsl && Big::to_big(&order.orig_sz).is_some_and(|size| size.is_zero())
}

/// `limitPx * origSz` as a JS number.
pub fn get_order_value(order: &FrontendOpenOrder) -> Option<f64> {
    let limit_px = Big::to_big(&order.limit_px)?;
    let orig_sz = Big::to_big(&order.orig_sz)?;
    Some(limit_px.times(&orig_sz).to_number())
}

/// One `{a, o}` of a `cancel` action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OrderCancel {
    pub a: u64,
    pub o: u64,
}

/// Cancels for every order, or `None` if any coin is not in the market model.
pub fn get_order_cancels<'a>(
    orders: impl IntoIterator<Item = (&'a str, u64)>,
    model: &MarketModel,
) -> Option<Vec<OrderCancel>> {
    orders
        .into_iter()
        .map(|(coin, oid)| {
            model.coin_asset_id(coin).map(|asset| OrderCancel {
                a: asset.get(),
                o: oid,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TpSlOrderInfo {
    pub tp_price: Option<f64>,
    pub sl_price: Option<f64>,
    pub tp_order_id: Option<u64>,
    pub sl_order_id: Option<u64>,
}

/// The first take profit and first stop per coin among trigger orders, in the order the coins
/// first appear.
pub fn build_tp_sl_orders_by_coin(orders: &[FrontendOpenOrder]) -> Vec<(String, TpSlOrderInfo)> {
    let mut by_coin: Vec<(String, TpSlOrderInfo)> = Vec::new();
    for order in orders {
        if !order.is_trigger {
            continue;
        }
        let trigger_px = Big::to_big(&order.trigger_px).map(|px| px.to_number());
        let Some(trigger_px) = trigger_px.filter(|px| *px > 0.0) else {
            continue;
        };
        let at = match by_coin.iter().position(|(coin, _)| *coin == order.coin) {
            Some(at) => at,
            None => {
                by_coin.push((order.coin.clone(), TpSlOrderInfo::default()));
                by_coin.len() - 1
            }
        };
        let entry = &mut by_coin[at].1;
        // `!existing.tpPrice`: an unset or zero price.
        if is_take_profit_order(order) && entry.tp_price.is_none_or(|px| px == 0.0) {
            entry.tp_price = Some(trigger_px);
            entry.tp_order_id = Some(order.oid);
        } else if is_stop_order(order) && entry.sl_price.is_none_or(|px| px == 0.0) {
            entry.sl_price = Some(trigger_px);
            entry.sl_order_id = Some(order.oid);
        }
    }
    by_coin
}

/// The chart line label: `TP`, `SL`, or the limit side.
pub fn get_order_line_label(order: &FrontendOpenOrder) -> &'static str {
    if is_take_profit_order(order) {
        "TP"
    } else if is_stop_order(order) {
        "SL"
    } else if order.side == "B" {
        "Limit Buy"
    } else {
        "Limit Sell"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TriggerLabel {
    Stop,
    #[serde(rename = "Take Profit")]
    TakeProfit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExecutionLabel {
    Market,
    Limit,
}

/// The orders table's type column. The TS also returns a CSS class per trigger label, which
/// stays in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderTypeConfig {
    pub full_label: String,
    pub trigger_label: Option<TriggerLabel>,
    pub execution_label: ExecutionLabel,
    pub reduce_only: bool,
}

pub fn get_order_type_config(order: &FrontendOpenOrder) -> OrderTypeConfig {
    let suffix = if order.reduce_only { " RO" } else { "" };
    let trigger_label = if is_stop_order(order) {
        Some(TriggerLabel::Stop)
    } else if is_take_profit_order(order) {
        Some(TriggerLabel::TakeProfit)
    } else {
        None
    };
    OrderTypeConfig {
        full_label: format!("{}{suffix}", order.order_type),
        trigger_label,
        execution_label: if order.order_type.ends_with("Market") {
            ExecutionLabel::Market
        } else {
            ExecutionLabel::Limit
        },
        reduce_only: order.reduce_only,
    }
}

/// An order history status as the history table shows it.
pub fn format_order_history_status(status: &str) -> &str {
    if status == "outcomeSettledCanceled" {
        "Canceled: Market settled"
    } else {
        status
    }
}

pub fn is_canceled_order_history_status(status: &str) -> bool {
    status == "canceled" || status == "outcomeSettledCanceled"
}
