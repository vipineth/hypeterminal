//! The order ticket without the UI: the web's order-entry store (`use-order-entry-store.ts`) as
//! [`Form`], and `useTradeTicket` with `useOrderEntryData` and `deriveOrderEntry` as [`derive`],
//! a pure function of the form and what the app knows. Validation, prices, sizes, plans and
//! metrics are ht-core's ports of the web's functions.

use ht_core::account::{
    AccountState, Collateral, QuoteCheck, Shortfall, get_liquidation_info, get_order_metrics,
    get_trade_collateral, limit_decimal_input, to_number, to_number_or_zero, truncate_decimals,
};
use ht_core::big::Big;
use ht_core::market::{Market, MarketKind};
use ht_core::order_form::{
    BaseOrderInput, FormValidation, OrderFields, PerpOrderFields, SpotOrderFields, validate_order,
};
use ht_core::order_format::{Side, TpSl};
use ht_core::order_plan::{
    AttachedTpSl, LimitEntry, MarketEntry, OrderIntent, OrderType, PercentInput, Plan, PlanError,
    QUOTE_SIZE_DECIMALS, ScaleEntry, SizeMode, SpotBalance, TriggerEntry, TwapEntry, build_plan,
    order_price, size_for_mode_toggle, size_for_percent, size_from_input,
};
use ht_core::signing::{OrderKind, Tif};
use ht_core::wire_account::Leverage;

use super::{OrderLabel, QueueOrderType, Reading, Stamp, Submission};

/// `DEFAULT_LEVERAGE`.
const DEFAULT_LEVERAGE: u32 = 10;
/// `ORDER_FEE_RATE_*`: the fee tier the web shows before the user's own rates load.
const FEE_TAKER: f64 = 0.00045;
const FEE_MAKER: f64 = 0.00015;
const FEE_SPOT_TAKER: f64 = 0.0007;
const FEE_SPOT_MAKER: f64 = 0.0004;
/// `SIZE_PERCENT_OPTIONS`.
pub const SIZE_PERCENTS: [u32; 5] = [0, 25, 50, 75, 100];
const SCALE_LEVELS_DEFAULT: f64 = 4.0;
const TWAP_MINUTES_DEFAULT: f64 = 30.0;
pub const TWAP_HOURS_MAX: u32 = 24;
pub const TWAP_MINUTES_PER_INPUT_MAX: u32 = 59;

/// Which mode and market a typed size belongs to (`SizeUnit`): a size typed for BTC in USD is
/// not read once the market or mode changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeUnit {
    pub mode: SizeMode,
    pub asset_id: Option<u64>,
    pub sz_decimals: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginMode {
    Cross,
    Isolated,
}

/// `use-order-entry-store.ts`: what the user typed and picked.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub side: Side,
    pub order_type: OrderType,
    pub size_mode: SizeMode,
    pub size: String,
    pub size_unit: Option<SizeUnit>,
    pub limit_price: String,
    pub trigger_price: String,
    pub scale_start: String,
    pub scale_end: String,
    pub scale_levels: f64,
    pub twap_minutes: f64,
    pub twap_randomize: bool,
    pub reduce_only: bool,
    pub tp_sl_enabled: bool,
    pub tp_price: String,
    pub sl_price: String,
    pub tif: Tif,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            side: Side::Buy,
            order_type: OrderType::Market,
            size_mode: SizeMode::Base,
            size: String::new(),
            size_unit: None,
            limit_price: String::new(),
            trigger_price: String::new(),
            scale_start: String::new(),
            scale_end: String::new(),
            scale_levels: SCALE_LEVELS_DEFAULT,
            twap_minutes: TWAP_MINUTES_DEFAULT,
            twap_randomize: true,
            reduce_only: false,
            tp_sl_enabled: false,
            tp_price: String::new(),
            sl_price: String::new(),
            tif: Tif::Gtc,
        }
    }
}

impl Form {
    /// `setOrderType`: triggers are always reduce-only and carry no TP/SL; scale has no IOC.
    pub fn set_order_type(&mut self, order_type: OrderType) {
        let was_trigger = self.order_type.is_trigger();
        let is_trigger = order_type.is_trigger();
        if is_trigger {
            self.reduce_only = true;
        } else if was_trigger {
            self.reduce_only = false;
        }
        if is_trigger {
            self.tp_sl_enabled = false;
        }
        if order_type.is_scale() && self.tif == Tif::Ioc {
            self.tif = Tif::Gtc;
        }
        self.order_type = order_type;
    }

    /// `resetForm`: everything typed goes; side, order type and size mode stay.
    pub fn reset(&mut self) {
        *self = Self {
            side: self.side,
            order_type: self.order_type,
            size_mode: self.size_mode,
            ..Self::default()
        };
    }

    /// Values expressed in the previous market's units must not enter a new
    /// order. Keep the user's side, order type, size mode and order options.
    pub fn clear_market_values(&mut self) {
        self.size.clear();
        self.size_unit = None;
        self.limit_price.clear();
        self.trigger_price.clear();
        self.scale_start.clear();
        self.scale_end.clear();
        self.tp_price.clear();
        self.sl_price.clear();
    }

    /// The web's book click: a limit order at the clicked price.
    pub fn take_book_price(&mut self, price: f64) {
        self.set_order_type(OrderType::Limit);
        self.limit_price = ht_core::big::js_number_string(price);
    }
}

/// A typed number as the web's `NumberInput` accepts it: digits and at most one point, nothing
/// else (no sign, no exponent), then `limitDecimalInput`. Text that fails keeps `previous`.
pub fn accept_number(previous: &str, typed: &str, max_decimals: usize) -> String {
    if !is_number_text(typed) {
        return previous.to_owned();
    }
    limit_decimal_input(typed, max_decimals)
}

/// `/^\d*\.?\d*$/`.
pub fn is_number_text(text: &str) -> bool {
    let mut points = 0;
    text.chars().all(|c| {
        if c == '.' {
            points += 1;
            points == 1
        } else {
            c.is_ascii_digit()
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Disconnected,
    /// The saved or pasted agent is being checked: the web's wallet and agent are loading.
    Checking,
    Connected,
}

/// Everything besides the form that `useTradeTicket` reads.
pub struct Inputs<'a> {
    pub market: Option<&'a Market>,
    /// `market.markPx`, the context's mark.
    pub mark_px: Option<&'a str>,
    pub connection: Connection,
    pub account: &'a AccountState,
    /// `activeAssetData` for the connected account on this market.
    pub quote: &'a QuoteCheck,
    /// This market's position size (`szi`), if any.
    pub position_szi: Option<&'a str>,
    pub submitting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonAction {
    Connect,
    Deposit,
    Submit,
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Buy,
    Sell,
    Neutral,
}

/// `useButtonContent`, without the web's chain switch and agent registration: the desktop
/// connects with an agent the web already approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonContent {
    pub text: String,
    pub action: ButtonAction,
    pub disabled: bool,
    pub variant: ButtonVariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub is_leveraged: bool,
    pub has_tp_sl: bool,
    pub has_reduce_only: bool,
    pub max_leverage: u32,
    pub is_only_isolated: bool,
}

/// `getMarketCapabilities`.
pub fn capabilities(market: Option<&Market>) -> Capabilities {
    match market.and_then(Market::perp) {
        Some(perp) => Capabilities {
            is_leveraged: true,
            has_tp_sl: true,
            has_reduce_only: true,
            max_leverage: perp.max_leverage,
            is_only_isolated: !perp.cross_allowed(),
        },
        None => Capabilities {
            is_leveraged: false,
            has_tp_sl: false,
            has_reduce_only: false,
            max_leverage: 1,
            is_only_isolated: false,
        },
    }
}

/// What the panel renders and submits.
#[derive(Debug, Clone)]
pub struct Ticket {
    pub is_spot: bool,
    pub base_token: String,
    pub capabilities: Capabilities,
    pub sz_decimals: u32,
    pub price_decimals: u32,
    pub size_input: String,
    pub size_input_decimals: u32,
    pub available_balance: f64,
    pub available_token: String,
    pub collateral: Collateral,
    pub max_size: f64,
    pub order_size: String,
    pub size_value: f64,
    pub order_value: f64,
    pub side_labels: (&'static str, &'static str),
    pub size_mode_label: String,
    pub conversion_price: f64,
    pub fee_rate_percent: String,
    pub margin_required: f64,
    pub estimated_fee: f64,
    pub liq_price: Option<f64>,
    pub liq_warning: bool,
    pub leverage: u32,
    pub margin_mode: MarginMode,
    pub position_size: f64,
    pub can_use_tp_sl: bool,
    pub reduce_only: bool,
    pub validation: FormValidation,
    pub show_validation_errors: bool,
    pub button: ButtonContent,
    pub form_disabled: bool,
}

impl Ticket {
    /// `getSliderValue`.
    pub fn slider_value(&self) -> f64 {
        if self.size_value <= 0.0 || self.max_size <= 0.0 {
            return 0.0;
        }
        let ratio = Big::from_f64(self.size_value)
            .ok()
            .zip(Big::from_f64(self.max_size).ok())
            .and_then(|(size, max)| size.div(&max))
            .map_or(0.0, |ratio| ratio.times(&Big::from_int(100)).to_number());
        ratio.min(100.0)
    }
}

/// `getBaseQuoteFromPairName`.
fn base_quote(market: &Market) -> (String, String) {
    let separator = if market.kind() == MarketKind::Spot {
        '/'
    } else {
        '-'
    };
    let pair = crate::markets::pair_name(market);
    let mut parts = pair.splitn(2, separator);
    (
        parts.next().unwrap_or_default().to_owned(),
        parts.next().unwrap_or_default().to_owned(),
    )
}

fn size_unit(market: Option<&Market>, mode: SizeMode) -> SizeUnit {
    SizeUnit {
        mode,
        asset_id: market.map(|m| m.asset_id().get()),
        sz_decimals: market.map_or(0, Market::sz_decimals),
    }
}

/// `readSizeInput`.
fn read_size_input(form: &Form, current: SizeUnit) -> String {
    match form.size_unit {
        Some(typed) if typed == current => form.size.clone(),
        _ => String::new(),
    }
}

fn leverage_of(quote: &QuoteCheck) -> Option<&Leverage> {
    match quote {
        QuoteCheck::Live(data) => Some(&data.leverage),
        _ => None,
    }
}

/// `getDefaultLeverage`: the market's cap, at most 10x.
fn default_leverage(market: Option<&Market>) -> u32 {
    let max = market
        .and_then(Market::perp)
        .map_or(1, |perp| perp.max_leverage);
    DEFAULT_LEVERAGE.min(max.max(1))
}

/// `getMarketFeeRates` over the web's default tier.
fn fee_rates(market: Option<&Market>) -> (f64, f64) {
    let (taker, maker) = match market.map(Market::kind) {
        Some(MarketKind::Spot) => (FEE_SPOT_TAKER, FEE_SPOT_MAKER),
        _ => (FEE_TAKER, FEE_MAKER),
    };
    let Some(perp) = market
        .filter(|m| m.kind() == MarketKind::BuilderPerp)
        .and_then(Market::perp)
    else {
        return (taker, maker);
    };
    let growth = if perp.growth_mode { 0.1 } else { 1.0 };
    let max_scale = if perp.growth_mode { 10.0 } else { 3.0 };
    let deployer = perp
        .deployer_fee_scale
        .and_then(|scale| scale.to_string().parse::<f64>().ok())
        .unwrap_or(max_scale);
    let multiplier = if deployer < 1.0 {
        deployer + 1.0
    } else {
        deployer * 2.0
    };
    let scale = multiplier * growth;
    let maker = if maker > 0.0 {
        maker * scale
    } else {
        maker * growth
    };
    (taker * scale, maker)
}

/// `getMaxSizeForOrderEntry`.
fn max_size(
    connected: bool,
    is_spot: bool,
    side: Side,
    price: f64,
    spot: SpotBalance,
    perp_max: f64,
    sz_decimals: u32,
) -> f64 {
    if !connected {
        return 0.0;
    }
    if is_spot {
        let floor = |value: f64| {
            ht_core::account::floor(&ht_core::big::js_number_string(value), sz_decimals)
                .filter(|n| n.is_finite())
                .unwrap_or(0.0)
        };
        return match side {
            Side::Buy => {
                if spot.quote_available <= 0.0 || price <= 0.0 {
                    return 0.0;
                }
                let size = Big::from_f64(spot.quote_available)
                    .ok()
                    .zip(Big::from_f64(price).ok())
                    .and_then(|(quote, px)| quote.div(&px))
                    .map_or(0.0, |size| size.to_number());
                floor(size)
            }
            Side::Sell => floor(spot.base_available),
        };
    }
    perp_max.max(0.0)
}

/// `getOrderValue`.
fn order_value(size_value: f64, price: f64) -> f64 {
    if size_value <= 0.0 || price <= 0.0 || !size_value.is_finite() || !price.is_finite() {
        return 0.0;
    }
    Big::from_f64(size_value)
        .ok()
        .zip(Big::from_f64(price).ok())
        .map_or(0.0, |(sz, px)| sz.times(&px).to_number())
}

/// `useTradeTicket`.
pub fn derive(form: &Form, inputs: &Inputs) -> Ticket {
    let market = inputs.market;
    let connected = inputs.connection != Connection::Disconnected;
    let is_spot = market.is_some_and(|m| m.kind() == MarketKind::Spot);
    let capabilities = capabilities(market);
    let sz_decimals = market.map_or(0, Market::sz_decimals);
    let price_decimals = market.map_or(0, Market::price_decimals);
    let (base_token, quote_token) = market.map(base_quote).unwrap_or_default();
    let mark_px = inputs.mark_px.map_or(0.0, to_number_or_zero);
    let order_type = form.order_type;

    let price = order_price(
        order_type,
        mark_px,
        &form.limit_price,
        &form.trigger_price,
        &form.scale_start,
        &form.scale_end,
    )
    .unwrap_or(0.0);
    let conversion_price = if price > 0.0 { price } else { mark_px.max(0.0) };

    let collateral = match market {
        Some(market) => get_trade_collateral(inputs.account, market, form.side, inputs.quote),
        None => Collateral::Pending {
            reason: ht_core::account::PendingReason::Account,
        },
    };
    let (available_balance, available_token, perp_max, shortfall) = match &collateral {
        Collateral::Ready {
            token,
            available,
            max_size,
            shortfall,
            ..
        } => (
            to_number_or_zero(available),
            token.display_name.clone(),
            max_size.as_deref().map_or(0.0, to_number_or_zero),
            shortfall.clone(),
        ),
        _ => (
            0.0,
            market
                .and_then(Market::perp)
                .map_or(quote_token.clone(), |perp| perp.quote.display_name.clone()),
            0.0,
            None,
        ),
    };
    let spot_balance = SpotBalance {
        base_available: if is_spot && form.side == Side::Sell {
            available_balance
        } else {
            0.0
        },
        quote_available: if is_spot && form.side == Side::Buy {
            available_balance
        } else {
            0.0
        },
    };
    let max_size = max_size(
        connected,
        is_spot,
        form.side,
        conversion_price,
        spot_balance,
        perp_max,
        sz_decimals,
    );
    let size_input = read_size_input(form, size_unit(market, form.size_mode));
    let order_size = size_from_input(&size_input, form.size_mode, conversion_price, sz_decimals)
        .unwrap_or_else(|_| "0".into());
    let size_value: f64 = order_size.parse().unwrap_or(0.0);
    let order_value = order_value(size_value, conversion_price);
    let side_labels = if is_spot {
        ("Buy", "Sell")
    } else {
        ("Long", "Short")
    };
    let size_mode_label = match form.size_mode {
        SizeMode::Base if base_token.is_empty() => "---".to_owned(),
        SizeMode::Base => base_token.clone(),
        SizeMode::Quote => quote_token.clone(),
    };

    let (taker, maker) = fee_rates(market);
    let fee_rate = if order_type.is_taker() { taker } else { maker };
    let fee_rate_percent = format!("{}%", ht_core::big::js_number_to_fixed(fee_rate * 100.0, 4));

    let on_chain = leverage_of(inputs.quote).filter(|_| connected);
    let margin_mode = if capabilities.is_only_isolated {
        MarginMode::Isolated
    } else {
        match on_chain {
            Some(Leverage::Isolated { .. }) => MarginMode::Isolated,
            _ => MarginMode::Cross,
        }
    };
    let leverage = match on_chain {
        Some(Leverage::Cross { value } | Leverage::Isolated { value, .. }) => *value,
        None => default_leverage(market),
    };
    let leverage_number = capabilities.is_leveraged.then_some(f64::from(leverage));
    let metrics = get_order_metrics(size_value, price, leverage_number, fee_rate).ok();
    let liq = get_liquidation_info(price, size_value, leverage_number, form.side).ok();

    let can_use_tp_sl = capabilities.has_tp_sl && order_type.can_use_tp_sl();
    let reduce_only = capabilities.has_reduce_only && form.reduce_only;
    let position_size = inputs.position_szi.map_or(0.0, to_number_or_zero);

    let is_connected = inputs.connection == Connection::Connected;
    let loading = inputs.connection == Connection::Checking;
    let base = BaseOrderInput {
        is_connected: connected,
        is_wallet_loading: loading,
        available_balance,
        collateral_pending: !matches!(collateral, Collateral::Ready { .. }),
        has_market: market.is_some(),
        has_asset_index: market.is_some(),
        needs_agent_approval: !is_connected,
        is_ready_to_trade: is_connected,
        price,
        size_value,
        order_value,
        side: form.side,
        uses_limit_price: order_type.uses_limit_price(),
    };
    let fields = if is_spot {
        OrderFields::Spot(SpotOrderFields {
            base_available: spot_balance.base_available,
            quote_available: spot_balance.quote_available,
            base_token: base_token.clone(),
            quote_token: quote_token.clone(),
        })
    } else {
        OrderFields::Perp(PerpOrderFields {
            order_type,
            is_delisted: market.is_some_and(Market::is_delisted),
            mark_px,
            max_size,
            uses_trigger_price: order_type.uses_trigger_price(),
            trigger_price_num: to_number(&form.trigger_price),
            trigger_price_input: form.trigger_price.clone(),
            stop_order: order_type.is_stop(),
            scale_order: order_type.is_scale(),
            twap_order: order_type.is_twap(),
            scale_start_price_num: to_number(&form.scale_start),
            scale_end_price_num: to_number(&form.scale_end),
            scale_levels_num: Some(form.scale_levels),
            twap_minutes_num: Some(form.twap_minutes),
            tp_sl_enabled: form.tp_sl_enabled,
            can_use_tp_sl,
            tp_price_input: form.tp_price.clone(),
            sl_price_input: form.sl_price.clone(),
            limit_price_input: form.limit_price.clone(),
            live_mark_px: inputs.mark_px.map(str::to_owned),
            sz_decimals,
        })
    };
    let validation = validate_order(&base, &fields);
    let collateral_ready = matches!(collateral, Collateral::Ready { .. });
    let show_validation_errors = is_connected && collateral_ready && shortfall.is_none();
    let side_label = match form.side {
        Side::Buy => side_labels.0,
        Side::Sell => side_labels.1,
    };
    let button = button_content(
        connected,
        loading,
        &validation,
        &collateral,
        form.side,
        side_label,
        inputs.submitting,
    );
    let form_disabled =
        !connected || ht_core::account::locks_order_entry(shortfall.as_ref()) || !is_connected;

    Ticket {
        is_spot,
        base_token,
        capabilities,
        sz_decimals,
        price_decimals,
        size_input,
        size_input_decimals: match form.size_mode {
            SizeMode::Quote => QUOTE_SIZE_DECIMALS,
            SizeMode::Base => sz_decimals,
        },
        available_balance,
        available_token,
        collateral,
        max_size,
        order_size,
        size_value,
        order_value,
        side_labels,
        size_mode_label,
        conversion_price,
        fee_rate_percent,
        margin_required: metrics.map_or(0.0, |m| m.margin_required),
        estimated_fee: metrics.map_or(0.0, |m| m.estimated_fee),
        liq_price: liq.and_then(|l| l.liq_price),
        liq_warning: liq.is_some_and(|l| l.liq_warning),
        leverage,
        margin_mode,
        position_size,
        can_use_tp_sl,
        reduce_only,
        validation,
        show_validation_errors,
        button,
        form_disabled,
    }
}

fn button_content(
    connected: bool,
    loading: bool,
    validation: &FormValidation,
    collateral: &Collateral,
    side: Side,
    side_label: &str,
    submitting: bool,
) -> ButtonContent {
    let fixed = |text: &str, action, disabled| ButtonContent {
        text: text.to_owned(),
        action,
        disabled,
        variant: ButtonVariant::Neutral,
    };
    if !connected {
        return fixed("Connect Wallet", ButtonAction::Connect, false);
    }
    if validation.needs_approval {
        // The web's `getRegisterText` while the agent is loading. A desktop agent is approved
        // on the web before it connects, so loading is the only way here.
        let _ = loading;
        return fixed("Loading...", ButtonAction::Nothing, true);
    }
    match collateral {
        Collateral::Pending { .. } => {
            return fixed("Checking margin…", ButtonAction::Nothing, true);
        }
        Collateral::Unavailable => {
            return fixed("Account unavailable", ButtonAction::Nothing, true);
        }
        Collateral::Ready {
            shortfall: Some(Shortfall::NoFunds { .. }),
            ..
        } => return fixed("Deposit", ButtonAction::Deposit, false),
        Collateral::Ready { .. } => {}
    }
    ButtonContent {
        text: format!("Place {side_label} Order"),
        action: ButtonAction::Submit,
        disabled: !validation.can_submit || submitting,
        variant: match side {
            Side::Buy => ButtonVariant::Buy,
            Side::Sell => ButtonVariant::Sell,
        },
    }
}

/// `handleSizePercentApply`: nothing when there is no max size.
pub fn size_for_percent_of(form: &Form, ticket: &Ticket, pct: f64) -> Option<String> {
    if ticket.max_size <= 0.0 {
        return None;
    }
    size_for_percent(&PercentInput {
        pct,
        is_spot: ticket.is_spot,
        side: form.side,
        mode: form.size_mode,
        price: ticket.conversion_price,
        max_size: ticket.max_size,
        spot_balance: SpotBalance {
            base_available: if ticket.is_spot && form.side == Side::Sell {
                ticket.available_balance
            } else {
                0.0
            },
            quote_available: if ticket.is_spot && form.side == Side::Buy {
                ticket.available_balance
            } else {
                0.0
            },
        },
        sz_decimals: ticket.sz_decimals,
    })
    .ok()
    .filter(|size| !size.is_empty())
}

/// `setSizeInput`: a size typed in the current mode and market.
pub fn set_size(form: &mut Form, market: Option<&Market>, size: String) {
    form.size = size;
    form.size_unit = Some(size_unit(market, form.size_mode));
}

/// `toggleSizeMode`: the typed size converts to the other unit.
pub fn toggle_size_mode(form: &mut Form, market: Option<&Market>, ticket: &Ticket) {
    let next = match form.size_mode {
        SizeMode::Base => SizeMode::Quote,
        SizeMode::Quote => SizeMode::Base,
    };
    let converted = size_for_mode_toggle(
        ticket.size_value,
        form.size_mode,
        ticket.conversion_price,
        ticket.sz_decimals,
    )
    .unwrap_or_default();
    form.size = converted;
    form.size_unit = Some(size_unit(market, next));
    form.size_mode = next;
}

/// `toEntryIntent` / `toTwapIntent`: the web's flat entry mapped onto the variant its order type
/// selects, as `ht-core`'s parity tests map it.
pub fn intent(form: &Form, ticket: &Ticket, mark_px: &str, slippage_bps: f64) -> OrderIntent {
    let size = ticket.order_size.clone();
    let side = form.side;
    let tp_sl = (form.tp_sl_enabled && ticket.can_use_tp_sl).then(|| AttachedTpSl {
        tp_price: form.tp_price.clone(),
        sl_price: form.sl_price.clone(),
    });
    let trigger = |tpsl, limit_price: Option<String>| {
        OrderIntent::Trigger(TriggerEntry {
            side,
            size: size.clone(),
            tpsl,
            trigger_price: form.trigger_price.clone(),
            limit_price,
        })
    };
    match form.order_type {
        OrderType::Market => OrderIntent::Market(MarketEntry {
            side,
            size,
            mark_px: mark_px.to_owned(),
            slippage_bps,
            reduce_only: ticket.reduce_only,
            tp_sl,
        }),
        OrderType::Limit => OrderIntent::Limit(LimitEntry {
            side,
            size,
            price: form.limit_price.clone(),
            tif: form.tif,
            reduce_only: ticket.reduce_only,
            tp_sl,
        }),
        OrderType::StopMarket => trigger(TpSl::Sl, None),
        OrderType::StopLimit => trigger(TpSl::Sl, Some(form.limit_price.clone())),
        OrderType::TakeProfitMarket => trigger(TpSl::Tp, None),
        OrderType::TakeProfitLimit => trigger(TpSl::Tp, Some(form.limit_price.clone())),
        OrderType::Scale => OrderIntent::Scale(ScaleEntry {
            side,
            size,
            start_price: form.scale_start.clone(),
            end_price: form.scale_end.clone(),
            levels: Some(form.scale_levels),
            tif: form.tif,
            reduce_only: ticket.reduce_only,
        }),
        OrderType::Twap => OrderIntent::Twap(TwapEntry {
            side,
            size,
            mark_px: mark_px.to_owned(),
            reduce_only: ticket.reduce_only,
            minutes: Some(form.twap_minutes),
            randomize: form.twap_randomize,
        }),
    }
}

/// `getQueueOrderType`.
fn queue_order_type(order_type: OrderType) -> QueueOrderType {
    match order_type {
        OrderType::Twap => QueueOrderType::Twap,
        OrderType::Scale => QueueOrderType::Scale,
        t if t.is_trigger() => QueueOrderType::Trigger,
        OrderType::Limit => QueueOrderType::Limit,
        _ => QueueOrderType::Market,
    }
}

/// The plan `handleSubmit` sends, with the toast it shows. `Err` is the web's `notSent` text.
pub fn submission(
    form: &Form,
    ticket: &Ticket,
    market: &Market,
    mark_px: &str,
    slippage_bps: f64,
    stamp: &Stamp,
) -> Result<Submission, PlanError> {
    let intent = intent(form, ticket, mark_px, slippage_bps);
    let plan = build_plan(market, &intent)?;
    let order_type = queue_order_type(form.order_type);
    let market_label = if market.kind() == MarketKind::BuilderPerp {
        market.name().to_owned()
    } else {
        ticket.base_token.clone()
    };
    let mut label = OrderLabel {
        market: market_label,
        is_buy: form.side == Side::Buy,
        size: truncate_decimals(&ticket.order_size, ticket.sz_decimals),
        price: None,
        order_type,
        tp_price: None,
        sl_price: None,
    };
    let reading = match &plan {
        Plan::Twap(_) => Reading::Twap {
            plan: stamp.plan_id,
            label,
        },
        Plan::Orders(orders) => {
            let trigger_price = |order: &ht_core::signing::OrderWire| match &order.kind {
                OrderKind::Trigger {
                    is_market: true,
                    trigger_px,
                    ..
                } => trigger_px.as_str().to_owned(),
                _ => order.price.as_str().to_owned(),
            };
            let find = |tpsl: ht_core::signing::TpSl| {
                orders.orders.iter().find_map(|order| match &order.kind {
                    OrderKind::Trigger {
                        tpsl: kind,
                        trigger_px,
                        ..
                    } if *kind == tpsl => Some(trigger_px.as_str().to_owned()),
                    _ => None,
                })
            };
            if order_type != QueueOrderType::Market {
                label.price = orders.orders.first().map(trigger_price);
            }
            let attached = form.tp_sl_enabled && ticket.can_use_tp_sl;
            if attached && ht_core::account::is_positive(&form.tp_price) {
                label.tp_price = find(ht_core::signing::TpSl::Tp);
            }
            if attached && ht_core::account::is_positive(&form.sl_price) {
                label.sl_price = find(ht_core::signing::TpSl::Sl);
            }
            Reading::Ticket {
                plan: stamp.plan_id,
                label,
                legs: orders.legs(),
                sizes: orders
                    .orders
                    .iter()
                    .map(|order| order.size.as_str().to_owned())
                    .collect(),
            }
        }
    };
    Ok(Submission {
        action: plan.into_action(&stamp.plan_id, stamp.builder.clone()),
        reading,
    })
}

/// The web's slippage summary line, from the slippage setting.
pub fn slippage_percent_text(percent: f64) -> String {
    format!("{percent}%")
}

/// `TradeFormTwap`'s hours and minutes inputs over the stored total.
pub fn twap_hours_minutes(total: f64) -> (u32, u32) {
    let total = total.max(0.0) as u32;
    (total / 60, total % 60)
}

/// `handleHoursChange` / `handleMinutesChange`.
pub fn twap_total(hours: &str, minutes: &str) -> f64 {
    let read = |text: &str, max: u32| {
        let n = text.trim().parse::<f64>().unwrap_or(0.0);
        (n.floor().max(0.0) as u32).min(max)
    };
    let total = read(hours, TWAP_HOURS_MAX) * 60 + read(minutes, TWAP_MINUTES_PER_INPUT_MAX);
    f64::from(total.min(ht_core::order_plan::TWAP_MINUTES_MAX))
}

/// `setScaleLevels(Number(value) || 4)`.
pub fn scale_levels(text: &str) -> f64 {
    match text.trim().parse::<f64>() {
        Ok(n) if n != 0.0 && n.is_finite() => n,
        _ => SCALE_LEVELS_DEFAULT,
    }
}
