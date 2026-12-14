//! Order intents to the exact Hyperliquid actions the web app sends. Port of `buildOrderPlan`
//! (`domain/trade/order-intent.ts`), `buildOrders` and `getMinNotionalError`
//! (`domain/trade/orders.ts`), `buildTwapPlan` (`domain/trade/twap.ts`), `getMarketPrice`
//! (`domain/trade/order/price.ts`) and how `use-submit-plan.ts` hands a plan to the SDK: cloids
//! from a 14-byte plan id plus the leg index, and the builder fee on every order action.
//!
//! The web's flat entry form becomes one variant per order type, each holding only the fields
//! that type reads. Randomness stays outside: the caller passes the plan id.

mod big;
mod price;
mod size;
mod validate;

use std::fmt;

use big::{Big, BigError, Rounding};
pub use price::{OrderType, market_price, order_price};
pub use size::{
    PercentInput, QUOTE_SIZE_DECIMALS, SizeMode, SpotBalance, size_for_mode_toggle,
    size_for_percent, size_from_input,
};
pub use validate::{ActionError, MAX_SAFE_INTEGER, validate_l1_action, validate_user_action};

use crate::js;
use crate::market::{Market, MarketKind};
use crate::order_format::{
    self, OrderFormatError, PriceRounding, PricedMarket, Side, format_price_for_order,
    format_size_for_order, format_trigger_px_for_order,
};
use crate::signing::{
    Address, BuilderFee, Cloid, Grouping, L1Action, OrderAction, OrderKind, OrderWire, Tif,
    TwapOrderAction, TwapWire, WireDecimal,
};

pub const ORDER_MIN_NOTIONAL_USD: i64 = 10;
pub const OUTCOME_MIN_ORDER_VALUE: i64 = 1;
pub const TWAP_MINUTES_MIN: u32 = 5;
pub const TWAP_MINUTES_MAX: u32 = 1440;
pub const SCALE_LEVELS_MIN: u32 = 2;
pub const SCALE_LEVELS_MAX: u32 = 20;
pub const PLAN_ID_BYTES: usize = 14;

/// `DEFAULT_BUILDER_CONFIG` in `apps/terminal/src/config/hyperliquid.ts`.
pub const DEFAULT_BUILDER_ADDRESS: &str = "0x744e2f0b69456B42278B3e797a58Ff57e5180A7E";
/// Tenths of a basis point: 10 is 0.01%.
pub const DEFAULT_BUILDER_FEE: u32 = 10;

/// The builder fee the web app attaches to every order.
pub fn default_builder() -> BuilderFee {
    BuilderFee {
        builder: Address::parse(DEFAULT_BUILDER_ADDRESS).expect("a valid address"),
        fee: DEFAULT_BUILDER_FEE,
    }
}

/// TP/SL prices typed into an entry ticket with the TP/SL toggle on. A price that is empty or not
/// a positive number leaves its leg out, as on the web.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachedTpSl {
    pub tp_price: String,
    pub sl_price: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarketEntry {
    pub side: Side,
    pub size: String,
    pub mark_px: String,
    /// Basis points; fractional values are real (`0.07%` is `7.000000000000001`).
    pub slippage_bps: f64,
    pub reduce_only: bool,
    pub tp_sl: Option<AttachedTpSl>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitEntry {
    pub side: Side,
    pub size: String,
    pub price: String,
    pub tif: Tif,
    pub reduce_only: bool,
    pub tp_sl: Option<AttachedTpSl>,
}

/// Stop (`Sl`) and take-profit (`Tp`) entries. Always reduce-only. With no limit price the order
/// fills at market once triggered, using the trigger price as its limit.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerEntry {
    pub side: Side,
    pub size: String,
    pub tpsl: order_format::TpSl,
    pub trigger_price: String,
    pub limit_price: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScaleEntry {
    pub side: Side,
    pub size: String,
    pub start_price: String,
    pub end_price: String,
    /// Rounded and clamped to 2..=20; missing or not finite means 2.
    pub levels: Option<f64>,
    pub tif: Tif,
    pub reduce_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TwapEntry {
    pub side: Side,
    pub size: String,
    /// Only read on outcome markets, for the 1 USDC minimum.
    pub mark_px: String,
    pub reduce_only: bool,
    /// Rounded and clamped to 5..=1440; missing or not finite means 5.
    pub minutes: Option<f64>,
    pub randomize: bool,
}

/// Closes a position at market. `Reverse` uses the same fields and sends twice the size.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketClose {
    pub size: String,
    pub is_long: bool,
    pub mark_px: String,
    pub slippage_bps: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitClose {
    pub size: String,
    pub is_long: bool,
    pub price: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Swap {
    pub side: Side,
    pub size: String,
    pub mark_px: String,
    pub slippage_bps: f64,
}

/// TP/SL on a whole position: size `0`, resized by the exchange as the position changes.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionTpSl {
    pub is_long: bool,
    pub tp_price: Option<String>,
    pub sl_price: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OrderIntent {
    Market(MarketEntry),
    Limit(LimitEntry),
    Trigger(TriggerEntry),
    Scale(ScaleEntry),
    Twap(TwapEntry),
    MarketClose(MarketClose),
    LimitClose(LimitClose),
    Reverse(MarketClose),
    /// A spot market order from the swap dialog.
    Swap(Swap),
    PositionTpSl(PositionTpSl),
}

/// Why a plan could not be built. The first five are `ORDER_PLAN_ERRORS` on the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    InvalidPrice,
    InvalidSize,
    BelowMinNotional,
    BelowOutcomeMinNotional,
    NoTpSl,
    /// A number with an exponent past a million digits.
    OutOfRange,
    /// A swap slippage or size-percent input that is NaN or infinite. The web throws a big.js
    /// error here.
    InvalidNumber,
    /// Swap slippage of -10000 bps, a zero divisor. The web throws a big.js error here.
    DivisionByZero,
    /// Closes, reverses and position TP/SL need a perp market; swaps need a spot market.
    WrongMarketKind,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPrice => "Order price is not a valid tick for this market",
            Self::InvalidSize => "Order size is below one lot",
            Self::BelowMinNotional => "Each order must be worth at least 10",
            Self::BelowOutcomeMinNotional => "Each outcome order must be worth at least 1 USDC",
            Self::NoTpSl => "No TP/SL provided",
            Self::OutOfRange => "Order number is too large",
            Self::InvalidNumber => "A number input is not finite",
            Self::DivisionByZero => "Slippage of -100% has no price",
            Self::WrongMarketKind => "This order does not apply to this market",
        })
    }
}

impl std::error::Error for PlanError {}

impl From<OrderFormatError> for PlanError {
    fn from(error: OrderFormatError) -> Self {
        match error {
            OrderFormatError::InvalidPrice => Self::InvalidPrice,
            OrderFormatError::InvalidSize => Self::InvalidSize,
            OrderFormatError::OutOfRange => Self::OutOfRange,
        }
    }
}

impl From<BigError> for PlanError {
    fn from(error: BigError) -> Self {
        match error {
            BigError::OutOfRange => Self::OutOfRange,
            BigError::DivisionByZero => Self::DivisionByZero,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderPlan {
    /// Legs without cloids; `into_action` assigns them.
    pub orders: Vec<OrderWire>,
    pub grouping: Grouping,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Orders(OrderPlan),
    Twap(TwapWire),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegRole {
    Entry,
    TakeProfit,
    StopLoss,
    Order,
    ScaleLeg,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLeg {
    pub role: LegRole,
    pub price: WireDecimal,
}

/// The random part of a plan's cloids (`createPlanId`). The caller draws the bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlanId([u8; PLAN_ID_BYTES]);

impl PlanId {
    pub const fn from_bytes(bytes: [u8; PLAN_ID_BYTES]) -> Self {
        Self(bytes)
    }

    /// `0x` + plan id + the leg index as four hex digits.
    pub fn cloid(&self, index: usize) -> Cloid {
        let index = u16::try_from(index).expect("a plan has far fewer than 65536 legs");
        let mut bytes = [0u8; 16];
        bytes[..PLAN_ID_BYTES].copy_from_slice(&self.0);
        bytes[PLAN_ID_BYTES..].copy_from_slice(&index.to_be_bytes());
        Cloid::from_bytes(bytes)
    }
}

impl fmt::Display for PlanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

impl OrderPlan {
    /// `describePlanLegs`.
    pub fn legs(&self) -> Vec<PlanLeg> {
        let count = self.orders.len();
        self.orders
            .iter()
            .enumerate()
            .map(|(index, order)| PlanLeg {
                role: leg_role(order, index, self.grouping, count),
                price: order.price.clone(),
            })
            .collect()
    }

    /// The order action `use-submit-plan.ts` hands the SDK: every leg gets its cloid.
    pub fn into_action(self, plan_id: &PlanId, builder: Option<BuilderFee>) -> L1Action {
        let orders = self
            .orders
            .into_iter()
            .enumerate()
            .map(|(index, order)| OrderWire {
                cloid: Some(plan_id.cloid(index)),
                ..order
            })
            .collect();
        L1Action::Order(OrderAction {
            orders,
            grouping: self.grouping,
            builder,
        })
    }
}

impl Plan {
    /// The action to sign. TWAPs carry neither cloids nor a builder fee, as on the web.
    pub fn into_action(self, plan_id: &PlanId, builder: Option<BuilderFee>) -> L1Action {
        match self {
            Self::Orders(plan) => plan.into_action(plan_id, builder),
            Self::Twap(twap) => L1Action::TwapOrder(TwapOrderAction {
                twap,
                details: None,
            }),
        }
    }
}

fn leg_role(order: &OrderWire, index: usize, grouping: Grouping, count: usize) -> LegRole {
    if grouping == Grouping::NormalTpsl && index == 0 {
        return LegRole::Entry;
    }
    if grouping != Grouping::Na
        && let OrderKind::Trigger { tpsl, .. } = order.kind
    {
        return match tpsl {
            crate::signing::TpSl::Tp => LegRole::TakeProfit,
            crate::signing::TpSl::Sl => LegRole::StopLoss,
        };
    }
    if count > 1 {
        LegRole::ScaleLeg
    } else {
        LegRole::Order
    }
}

/// `buildOrderPlan` for order intents, `buildTwapPlan` for TWAPs.
pub fn build_plan(market: &Market, intent: &OrderIntent) -> Result<Plan, PlanError> {
    let orders = match intent {
        OrderIntent::Twap(twap) => return build_twap(market, twap).map(Plan::Twap),
        OrderIntent::Market(entry) => market_entry(market, entry)?,
        OrderIntent::Limit(entry) => limit_entry(market, entry)?,
        OrderIntent::Trigger(entry) => trigger_entry(market, entry)?,
        OrderIntent::Scale(entry) => scale_entry(market, entry)?,
        OrderIntent::MarketClose(close) => market_close(perp_like(market)?, close, false)?,
        OrderIntent::Reverse(close) => market_close(perp_like(market)?, close, true)?,
        OrderIntent::LimitClose(close) => limit_close(perp_like(market)?, close)?,
        OrderIntent::Swap(swap) => swap_order(spot(market)?, swap)?,
        OrderIntent::PositionTpSl(tpsl) => position_tpsl(perp_like(market)?, tpsl)?,
    };
    check_min_notional(&orders.orders, market)?;
    Ok(Plan::Orders(orders))
}

fn perp_like(market: &Market) -> Result<&Market, PlanError> {
    match market.kind() {
        MarketKind::Perp | MarketKind::BuilderPerp => Ok(market),
        _ => Err(PlanError::WrongMarketKind),
    }
}

fn spot(market: &Market) -> Result<&Market, PlanError> {
    match market.kind() {
        MarketKind::Spot => Ok(market),
        _ => Err(PlanError::WrongMarketKind),
    }
}

fn wire(value: &str) -> WireDecimal {
    WireDecimal::parse(value).expect("formatted order numbers are plain decimals")
}

fn price(
    input: &str,
    market: &Market,
    side: Side,
    rounding: PriceRounding,
) -> Result<WireDecimal, PlanError> {
    Ok(wire(
        format_price_for_order(input, PricedMarket::from(market), side, rounding)?.as_str(),
    ))
}

fn trigger_px(
    input: &str,
    market: &Market,
    side: Side,
    tpsl: order_format::TpSl,
) -> Result<WireDecimal, PlanError> {
    Ok(wire(
        format_trigger_px_for_order(input, PricedMarket::from(market), side, tpsl)?.as_str(),
    ))
}

fn size(input: &str, market: &Market) -> Result<WireDecimal, PlanError> {
    Ok(wire(
        format_size_for_order(input, market.sz_decimals())?.as_str(),
    ))
}

fn order(
    market: &Market,
    side: Side,
    price: WireDecimal,
    size: WireDecimal,
    reduce_only: bool,
    kind: OrderKind,
) -> OrderWire {
    OrderWire {
        asset: market.asset_id().get(),
        is_buy: side == Side::Buy,
        price,
        size,
        reduce_only,
        kind,
        cloid: None,
    }
}

fn limit(tif: Tif) -> OrderKind {
    OrderKind::Limit { tif }
}

fn signing_tpsl(tpsl: order_format::TpSl) -> crate::signing::TpSl {
    match tpsl {
        order_format::TpSl::Tp => crate::signing::TpSl::Tp,
        order_format::TpSl::Sl => crate::signing::TpSl::Sl,
    }
}

fn opposite(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

fn close_side(is_long: bool) -> Side {
    if is_long { Side::Sell } else { Side::Buy }
}

/// `toBig`: trimmed, empty is no number, a malformed one too.
fn to_big(value: &str) -> Result<Option<Big>, PlanError> {
    let value = js::trim(value);
    if value.is_empty() {
        return Ok(None);
    }
    Ok(Big::parse(value)?)
}

/// `toSafeBig`: like `toBig`, with zero for no number.
fn to_safe_big(value: &str) -> Result<Big, PlanError> {
    Ok(to_big(value)?.unwrap_or_else(Big::zero))
}

/// `isPositive`: through a double, so a value that underflows to 0 or overflows to infinity is
/// not positive.
fn is_positive(value: &str) -> bool {
    match to_big(value) {
        Ok(Some(big)) => {
            let number = big.to_f64();
            number.is_finite() && number > 0.0
        }
        _ => false,
    }
}

/// `Math.round`: nearest integer, halves toward +infinity.
fn js_round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// `clampInt(Math.round(value), min, max)`: NaN and the infinities clamp to `min`.
fn clamp_rounded(value: f64, min: u32, max: u32) -> u32 {
    let rounded = js_round(value);
    if !rounded.is_finite() || rounded < f64::from(min) {
        return min;
    }
    if rounded > f64::from(max) {
        return max;
    }
    rounded as u32
}

fn attach_tpsl(
    orders: &mut Vec<OrderWire>,
    market: &Market,
    entry_side: Side,
    entry_size: &WireDecimal,
    tp_sl: Option<&AttachedTpSl>,
) -> Result<Grouping, PlanError> {
    let Some(tp_sl) = tp_sl else {
        return Ok(Grouping::Na);
    };
    let has_tp = is_positive(&tp_sl.tp_price);
    let has_sl = is_positive(&tp_sl.sl_price);
    let side = opposite(entry_side);
    for (has, input, tpsl) in [
        (has_tp, &tp_sl.tp_price, order_format::TpSl::Tp),
        (has_sl, &tp_sl.sl_price, order_format::TpSl::Sl),
    ] {
        if has {
            orders.push(tpsl_order(market, side, entry_size.clone(), input, tpsl)?);
        }
    }
    Ok(if has_tp || has_sl {
        Grouping::NormalTpsl
    } else {
        Grouping::Na
    })
}

fn tpsl_order(
    market: &Market,
    side: Side,
    size: WireDecimal,
    trigger: &str,
    tpsl: order_format::TpSl,
) -> Result<OrderWire, PlanError> {
    let limit_px = price(trigger, market, side, PriceRounding::Passive)?;
    let kind = OrderKind::Trigger {
        is_market: true,
        trigger_px: trigger_px(trigger, market, side, tpsl)?,
        tpsl: signing_tpsl(tpsl),
    };
    Ok(order(market, side, limit_px, size, true, kind))
}

fn market_entry(market: &Market, entry: &MarketEntry) -> Result<OrderPlan, PlanError> {
    let size = size(&entry.size, market)?;
    let limit_px = market_price(entry.side, &entry.mark_px, entry.slippage_bps)?;
    let limit_px = price(&limit_px, market, entry.side, PriceRounding::Aggressive)?;
    let mut orders = vec![order(
        market,
        entry.side,
        limit_px,
        size.clone(),
        entry.reduce_only,
        limit(Tif::FrontendMarket),
    )];
    let grouping = attach_tpsl(&mut orders, market, entry.side, &size, entry.tp_sl.as_ref())?;
    Ok(OrderPlan { orders, grouping })
}

fn limit_entry(market: &Market, entry: &LimitEntry) -> Result<OrderPlan, PlanError> {
    let size = size(&entry.size, market)?;
    let limit_px = price(&entry.price, market, entry.side, PriceRounding::Passive)?;
    let mut orders = vec![order(
        market,
        entry.side,
        limit_px,
        size.clone(),
        entry.reduce_only,
        limit(entry.tif),
    )];
    let grouping = attach_tpsl(&mut orders, market, entry.side, &size, entry.tp_sl.as_ref())?;
    Ok(OrderPlan { orders, grouping })
}

fn trigger_entry(market: &Market, entry: &TriggerEntry) -> Result<OrderPlan, PlanError> {
    let size = size(&entry.size, market)?;
    let limit_input = entry.limit_price.as_deref().unwrap_or(&entry.trigger_price);
    let limit_px = price(limit_input, market, entry.side, PriceRounding::Passive)?;
    let kind = OrderKind::Trigger {
        is_market: entry.limit_price.is_none(),
        trigger_px: trigger_px(&entry.trigger_price, market, entry.side, entry.tpsl)?,
        tpsl: signing_tpsl(entry.tpsl),
    };
    Ok(OrderPlan {
        orders: vec![order(market, entry.side, limit_px, size, true, kind)],
        grouping: Grouping::Na,
    })
}

fn scale_entry(market: &Market, entry: &ScaleEntry) -> Result<OrderPlan, PlanError> {
    let levels = clamp_rounded(
        js_round(entry.levels.unwrap_or(f64::from(SCALE_LEVELS_MIN))),
        SCALE_LEVELS_MIN,
        SCALE_LEVELS_MAX,
    );
    let steps = Big::from_int(i64::from(levels - 1));
    let start = to_safe_big(&entry.start_price)?;
    let span = to_safe_big(&entry.end_price)?.minus(&start)?;
    let mut sizes = allocate_scale_sizes(&entry.size, levels, market.sz_decimals())?;
    if span.is_negative() {
        sizes.reverse();
    }
    let passive = match entry.side {
        Side::Buy => Rounding::Down,
        Side::Sell => Rounding::Up,
    };
    let base = start.times(&steps)?;
    let mut orders = Vec::with_capacity(sizes.len());
    for (index, leg_size) in sizes.iter().enumerate() {
        let offset = span.times(&Big::from_int(index as i64))?;
        let leg_price = base.plus(&offset)?.div(&steps, passive)?;
        let leg_price = price(
            &leg_price.to_fixed(),
            market,
            entry.side,
            PriceRounding::Passive,
        )?;
        let leg_size = size(&leg_size.to_fixed(), market)?;
        orders.push(order(
            market,
            entry.side,
            leg_price,
            leg_size,
            entry.reduce_only,
            limit(entry.tif),
        ));
    }
    Ok(OrderPlan {
        orders,
        grouping: Grouping::Na,
    })
}

/// Whole lots split evenly; the first `total % levels` legs (cheapest first) take one more.
fn allocate_scale_sizes(total: &str, levels: u32, sz_decimals: u32) -> Result<Vec<Big>, PlanError> {
    let lots_per_unit = Big::pow10(sz_decimals);
    let total_lots = to_safe_big(total)?
        .times(&lots_per_unit)?
        .round(0, Rounding::Down);
    let level_count = Big::from_int(i64::from(levels));
    let base_lots = total_lots
        .div(&level_count, Rounding::HalfUp)?
        .round(0, Rounding::Down);
    let extra_lots = total_lots.minus(&base_lots.times(&level_count)?)?.to_f64();
    let one = Big::from_int(1);
    (0..levels)
        .map(|index| {
            let lots = if f64::from(index) < extra_lots {
                base_lots.plus(&one)?
            } else {
                base_lots.clone()
            };
            Ok(lots.div(&lots_per_unit, Rounding::HalfUp)?)
        })
        .collect()
}

fn market_close(
    market: &Market,
    close: &MarketClose,
    reverse: bool,
) -> Result<OrderPlan, PlanError> {
    let side = close_side(close.is_long);
    let limit_px = market_price(side, &close.mark_px, close.slippage_bps)?;
    let limit_px = price(&limit_px, market, side, PriceRounding::Aggressive)?;
    let size = if reverse {
        let doubled = to_safe_big(&close.size)?.times(&Big::from_int(2))?;
        size(&doubled.to_fixed(), market)?
    } else {
        size(&close.size, market)?
    };
    Ok(OrderPlan {
        orders: vec![order(
            market,
            side,
            limit_px,
            size,
            !reverse,
            limit(Tif::FrontendMarket),
        )],
        grouping: Grouping::Na,
    })
}

fn limit_close(market: &Market, close: &LimitClose) -> Result<OrderPlan, PlanError> {
    let side = close_side(close.is_long);
    let limit_px = price(&close.price, market, side, PriceRounding::Passive)?;
    let size = size(&close.size, market)?;
    Ok(OrderPlan {
        orders: vec![order(market, side, limit_px, size, true, limit(Tif::Gtc))],
        grouping: Grouping::Na,
    })
}

fn swap_order(market: &Market, swap: &Swap) -> Result<OrderPlan, PlanError> {
    let bps = Big::from_f64(swap.slippage_bps).ok_or(PlanError::InvalidNumber)?;
    let multiplier = Big::from_int(1).plus(&bps.div(&Big::from_int(10_000), Rounding::HalfUp)?)?;
    let mark = to_safe_big(&swap.mark_px)?;
    let limit_px = match swap.side {
        Side::Buy => mark.times(&multiplier)?,
        Side::Sell => mark.div(&multiplier, Rounding::HalfUp)?,
    };
    let limit_px = price(
        &limit_px.to_fixed(),
        market,
        swap.side,
        PriceRounding::Aggressive,
    )?;
    let size = size(&swap.size, market)?;
    Ok(OrderPlan {
        orders: vec![order(
            market,
            swap.side,
            limit_px,
            size,
            false,
            limit(Tif::FrontendMarket),
        )],
        grouping: Grouping::Na,
    })
}

fn position_tpsl(market: &Market, tpsl: &PositionTpSl) -> Result<OrderPlan, PlanError> {
    let side = close_side(tpsl.is_long);
    let mut orders = Vec::with_capacity(2);
    for (input, kind) in [
        (&tpsl.tp_price, order_format::TpSl::Tp),
        (&tpsl.sl_price, order_format::TpSl::Sl),
    ] {
        if let Some(input) = input {
            orders.push(tpsl_order(market, side, wire("0"), input, kind)?);
        }
    }
    if orders.is_empty() {
        return Err(PlanError::NoTpSl);
    }
    Ok(OrderPlan {
        orders,
        grouping: Grouping::PositionTpsl,
    })
}

fn min_order_value(market: &Market) -> Big {
    Big::from_int(match market.kind() {
        MarketKind::Outcome => OUTCOME_MIN_ORDER_VALUE,
        _ => ORDER_MIN_NOTIONAL_USD,
    })
}

fn notional(size: &str, price: &str) -> Result<Big, PlanError> {
    let parse = |value: &str| Big::parse(value).map(|big| big.expect("wire decimals parse"));
    Ok(parse(size)?.times(&parse(price)?)?)
}

/// `getMinNotionalError`: reduce-only legs are exempt, except on outcome markets.
fn check_min_notional(orders: &[OrderWire], market: &Market) -> Result<(), PlanError> {
    let is_outcome = market.kind() == MarketKind::Outcome;
    let minimum = min_order_value(market);
    for order in orders {
        if (is_outcome || !order.reduce_only)
            && notional(order.size.as_str(), order.price.as_str())? < minimum
        {
            return Err(if is_outcome {
                PlanError::BelowOutcomeMinNotional
            } else {
                PlanError::BelowMinNotional
            });
        }
    }
    Ok(())
}

fn build_twap(market: &Market, twap: &TwapEntry) -> Result<TwapWire, PlanError> {
    let size = size(&twap.size, market)?;
    if market.kind() == MarketKind::Outcome
        && to_safe_big(&twap.mark_px)?
            .times(&Big::parse(size.as_str())?.expect("a wire decimal"))?
            < min_order_value(market)
    {
        return Err(PlanError::BelowOutcomeMinNotional);
    }
    Ok(TwapWire {
        asset: market.asset_id().get(),
        is_buy: twap.side == Side::Buy,
        size,
        reduce_only: twap.reduce_only,
        minutes: clamp_rounded(
            twap.minutes.unwrap_or(0.0),
            TWAP_MINUTES_MIN,
            TWAP_MINUTES_MAX,
        ),
        randomize: twap.randomize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_round_ties_toward_positive_infinity() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(clamp_rounded(f64::INFINITY, 5, 1440), 5);
        assert_eq!(clamp_rounded(f64::NAN, 5, 1440), 5);
        assert_eq!(clamp_rounded(1440.5, 5, 1440), 1440);
        assert_eq!(clamp_rounded(4.5, 5, 1440), 5);
    }

    #[test]
    fn cloids_are_plan_id_then_index() {
        let plan = PlanId::from_bytes([0xab; PLAN_ID_BYTES]);
        assert_eq!(
            plan.cloid(17).to_string(),
            format!("0x{}0011", "ab".repeat(PLAN_ID_BYTES))
        );
    }
}
