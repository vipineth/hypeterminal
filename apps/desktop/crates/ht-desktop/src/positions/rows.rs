//! What each account tab shows, column by column, as the web's `components/trade/positions/*`
//! tabs compute it: numbers from `ht_core::account`, strings from `ht_core::display`.

use ht_core::account::{
    BalanceKind, BalanceRow, Balances, ExecutionLabel, TpSlOrderInfo, TriggerLabel, Venue,
    build_tp_sl_orders_by_coin, get_balance_decimals, get_balances, get_order_type_config,
    get_order_value, is_close_position_order, is_market_trigger_order, to_number,
    to_number_or_zero,
};
use ht_core::big::Big;
use ht_core::display::{
    FALLBACK, Locale, NumInput, NumberOpts, PriceOpts, SignDisplay, TokenOpts, format_number,
    format_percent, format_price, format_token, format_usd,
};
use ht_core::market::{Market, MarketModel};
use ht_core::wire_account::{
    FrontendOpenOrder, FundingPayment, HistoricalOrder, Position, TwapState, UserFill,
};

use super::format::{
    clock_duration, date_time, date_time_seconds, date_time_short, duration, liquidation_price,
    local_offset, to_fixed_1,
};
use super::table::{Cell, CellIcon, Column, Part, Row, RowAction, Tone, left, right};
use crate::markets::{Load, Markets};
use crate::user::{AccountData, Viewing};

const LOCALE: Locale = Locale::EnUs;
/// `MAX_HISTORY_ROWS`.
const MAX_HISTORY_ROWS: usize = 200;
/// `LIQ_WARNING_PROXIMITY`: the liquidation price turns red within 10% of the mark.
const LIQ_WARNING_PROXIMITY: f64 = 0.1;

const BALANCES: [Column; 6] = [
    left("Asset", 20.),
    right("Available", 14.),
    right("Total", 14.),
    right("USD Value", 16.),
    right("PNL", 16.),
    right("Actions", 20.),
];

const POSITIONS: [Column; 10] = [
    left("Asset", 8.),
    right("Size", 14.),
    right("Margin", 12.),
    right("Entry", 8.),
    right("Mark", 9.),
    right("Liq", 9.),
    right("Funding", 8.),
    right("PNL", 12.),
    right("TP/SL", 10.),
    right("Actions", 10.),
];

const OPEN_ORDERS: [Column; 8] = [
    left("", 3.),
    left("Time", 13.),
    left("Asset", 19.),
    left("Type", 15.),
    right("Price", 13.),
    right("Size", 15.),
    left("Trigger", 12.),
    right("Actions", 10.),
];

const TWAP: [Column; 8] = [
    left("Asset", 18.),
    right("Size", 10.),
    right("Executed", 10.),
    right("Avg Price", 14.),
    left("Time / Total", 14.),
    left("Reduce Only", 10.),
    left("Created", 14.),
    right("Actions", 10.),
];

const TRADE_HISTORY: [Column; 7] = [
    left("Asset", 14.),
    left("Type", 12.),
    right("Price", 14.),
    right("Size", 14.),
    right("Fee", 14.),
    right("PNL", 14.),
    right("Time", 18.),
];

const FUNDING_HISTORY: [Column; 5] = [
    left("Asset", 22.),
    right("Position", 18.),
    right("Rate", 18.),
    right("Payment", 22.),
    right("Time", 20.),
];

const ORDER_HISTORY: [Column; 7] = [
    left("Time", 14.),
    left("Asset", 18.),
    left("Type", 12.),
    right("Price", 14.),
    right("Size", 14.),
    left("Status", 12.),
    right("Updated", 16.),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Balances,
    Positions,
    OpenOrders,
    Twap,
    TradeHistory,
    FundingHistory,
    OrderHistory,
}

impl Tab {
    /// The web's `POSITIONS_TABS` order.
    pub const ALL: [Tab; 7] = [
        Tab::Balances,
        Tab::Positions,
        Tab::OpenOrders,
        Tab::Twap,
        Tab::TradeHistory,
        Tab::FundingHistory,
        Tab::OrderHistory,
    ];

    /// The dock panel's name and its elements' id prefix.
    pub fn id(self) -> &'static str {
        match self {
            Tab::Balances => "balances",
            Tab::Positions => "positions",
            Tab::OpenOrders => "open-orders",
            Tab::Twap => "twap",
            Tab::TradeHistory => "trade-history",
            Tab::FundingHistory => "funding-history",
            Tab::OrderHistory => "order-history",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Balances => "Balances",
            Tab::Positions => "Positions",
            Tab::OpenOrders => "Open Orders",
            Tab::Twap => "TWAP",
            Tab::TradeHistory => "Trade History",
            Tab::FundingHistory => "Funding History",
            Tab::OrderHistory => "Order History",
        }
    }

    pub fn columns(self) -> &'static [Column] {
        match self {
            Tab::Balances => &BALANCES,
            Tab::Positions => &POSITIONS,
            Tab::OpenOrders => &OPEN_ORDERS,
            Tab::Twap => &TWAP,
            Tab::TradeHistory => &TRADE_HISTORY,
            Tab::FundingHistory => &FUNDING_HISTORY,
            Tab::OrderHistory => &ORDER_HISTORY,
        }
    }

    /// Keep the column proportions usable at the smallest window size.
    pub fn table_width(self) -> f32 {
        match self {
            Tab::Positions => 960.,
            Tab::OpenOrders | Tab::Twap | Tab::OrderHistory => 940.,
            Tab::TradeHistory => 860.,
            Tab::Balances | Tab::FundingHistory => 740.,
        }
    }

    /// Two-line cells need the taller row.
    pub fn row_height(self) -> f32 {
        match self {
            Tab::Positions | Tab::OpenOrders => 36.,
            _ => 28.,
        }
    }

    fn nobody(self) -> &'static str {
        match self {
            Tab::Balances => "Connect your wallet to view balances.",
            Tab::Positions => "Connect your wallet to view positions.",
            Tab::OpenOrders => "Connect your wallet to view open orders.",
            Tab::Twap => "Connect your wallet to view TWAP orders.",
            Tab::TradeHistory => "Connect your wallet to view trade history.",
            Tab::FundingHistory => "Connect your wallet to view funding payments.",
            Tab::OrderHistory => "Connect your wallet to view order history.",
        }
    }

    fn loading(self) -> &'static str {
        match self {
            Tab::Balances => "Loading balances...",
            Tab::Positions => "Loading positions...",
            Tab::OpenOrders => "Loading open orders...",
            Tab::Twap => "Loading TWAP orders...",
            Tab::TradeHistory => "Loading trade history...",
            Tab::FundingHistory => "Loading funding history...",
            Tab::OrderHistory => "Loading order history...",
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Tab::Balances => "No balances found. Deposit funds to start trading.",
            Tab::Positions => "No active positions.",
            Tab::OpenOrders => "No open orders.",
            Tab::Twap => "No active TWAP orders.",
            Tab::TradeHistory => "No fills found.",
            Tab::FundingHistory => "No funding payments found.",
            Tab::OrderHistory => "No order history found.",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Caption {
    Text(Part),
    /// A write action; `None` shows it disabled.
    Action(&'static str, Option<RowAction>),
    /// The balances table's `Hide small` switch.
    HideSmall(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// No account: the web's prompt, plus the watch-only field.
    Nobody(&'static str),
    Message(&'static str),
    Rows(Vec<Row>),
}

/// The Open Orders header's select-all box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectAll {
    pub checked: bool,
    pub indeterminate: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabView {
    pub caption: Vec<Caption>,
    pub body: Body,
    pub select_all: Option<SelectAll>,
}

/// Which writes the rows may offer: only on the connected account's own rows, and not twice
/// while one is in flight.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Writes {
    pub enabled: bool,
    /// Assets with a close, reverse or TP/SL in flight.
    pub busy_assets: Vec<u64>,
    /// Orders with a cancel in flight.
    pub cancelling: Vec<u64>,
    /// A TWAP cancel in flight, which holds every TWAP's Cancel, as the web's one mutation does.
    pub cancelling_twap: bool,
    /// Open orders the user ticked. Ticks on orders no longer open are ignored.
    pub selected: Vec<u64>,
}

impl Writes {
    fn off_reason(&self) -> Option<&'static str> {
        (!self.enabled)
            .then_some("Connect a trading account to trade. Watched accounts are read-only.")
    }
}

pub fn view(
    tab: Tab,
    data: &AccountData,
    markets: &Markets,
    hide_small: bool,
    writes: &Writes,
    now_ms: u64,
) -> TabView {
    if data.viewing() == Viewing::Nobody {
        let caption = match tab {
            Tab::Balances => vec![Caption::HideSmall(hide_small)],
            Tab::OpenOrders => cancel_captions(None, None),
            _ => Vec::new(),
        };
        return TabView {
            caption,
            body: Body::Nobody(tab.nobody()),
            select_all: None,
        };
    }
    match tab {
        Tab::Balances => balances(data, markets, hide_small),
        Tab::Positions => positions(data, markets, writes),
        Tab::OpenOrders => open_orders(data, markets, writes),
        Tab::Twap => twaps(data, markets, writes, now_ms),
        Tab::TradeHistory => trade_history(data, markets),
        Tab::FundingHistory => funding_history(data, markets),
        Tab::OrderHistory => order_history(data, markets),
    }
}

/// `getTabCount` in `positions-panel.tsx`: the `(n)` after a tab's title, read from the data
/// without building any row. Positions and Open Orders count zero while loading, as on the web.
pub fn count(tab: Tab, data: &AccountData, markets: &Markets, hide_small: bool) -> Option<usize> {
    if data.viewing() == Viewing::Nobody {
        return None;
    }
    match tab {
        Tab::Balances => {
            let model = markets.model();
            let loading = *markets.load() != Load::Ready;
            match get_balances(
                &data.account_state(),
                model.dexes(),
                loading,
                hide_small,
                None,
            ) {
                Balances::Ready { perp, spot, .. } => Some(perp.len() + spot.len()),
                Balances::Loading | Balances::Error => None,
            }
        }
        Tab::Positions => Some(data.positions().map_or(0, |positions| positions.len())),
        Tab::OpenOrders => Some(data.open_orders().map_or(0, <[_]>::len)),
        Tab::Twap => Some(data.twap_states().map_or(0, <[_]>::len)),
        Tab::TradeHistory | Tab::FundingHistory | Tab::OrderHistory => None,
    }
}

fn body(tab: Tab, rows: Option<Vec<Row>>) -> Body {
    match rows {
        None => Body::Message(tab.loading()),
        Some(rows) if rows.is_empty() => Body::Message(tab.empty()),
        Some(rows) => Body::Rows(rows),
    }
}

fn count_caption(count: usize, noun: &str) -> Caption {
    Caption::Text(Part::new(format!("{count} {noun}"), Tone::Muted))
}

/// `Cancel selected` and `Cancel all`, each off without its action.
fn cancel_captions(
    cancel_selected: Option<RowAction>,
    cancel_all: Option<RowAction>,
) -> Vec<Caption> {
    vec![
        Caption::Action("Cancel selected", cancel_selected),
        Caption::Action("Cancel all", cancel_all),
    ]
}

fn decimals(value: Option<u32>) -> Option<u8> {
    value.map(|d| d.min(100) as u8)
}

/// `formatUSD`, which compacts from 10,000 unless told not to; no tab tells it not to.
fn usd(value: NumInput, except_zero: bool) -> String {
    format_usd(
        LOCALE,
        value,
        NumberOpts {
            sign_display: except_zero.then_some(SignDisplay::ExceptZero),
            ..NumberOpts::default()
        },
    )
}

fn price(value: NumInput, price_decimals: Option<u32>) -> String {
    format_price(
        LOCALE,
        value,
        PriceOpts {
            number: NumberOpts {
                decimals: decimals(price_decimals),
                ..NumberOpts::default()
            },
            trim_zeros: None,
        },
    )
}

fn token(value: NumInput, token_decimals: Option<u32>, symbol: Option<&str>) -> String {
    format_token(
        LOCALE,
        value,
        TokenOpts {
            number: NumberOpts {
                decimals: decimals(token_decimals),
                ..NumberOpts::default()
            },
            symbol,
        },
    )
}

/// `toBig(value)?.toNumber()`.
fn big_number(value: &str) -> Option<f64> {
    Big::to_big(value).map(|big| big.to_number())
}

/// `AssetDisplay`'s name: a spot pair, a perp's short name, a token, or the coin itself.
pub fn asset_name(model: &MarketModel, coin: &str) -> String {
    match model.market(coin) {
        Some(Market::Spot(market)) => market.pair_name.clone(),
        Some(Market::Perp(market) | Market::BuilderPerp(market)) => market.short_name.clone(),
        Some(Market::Outcome(market)) => market.name.clone(),
        None => model
            .token_named(coin)
            .map_or(coin, |token| token.display_name.as_str())
            .to_owned(),
    }
}

/// `AssetBadge`'s click: the coin's market, unless it has none here or is an outcome.
fn select_market(model: &MarketModel, coin: &str) -> Option<RowAction> {
    match model.market(coin)? {
        Market::Outcome(_) => None,
        _ => Some(RowAction::SelectMarket(coin.to_owned())),
    }
}

fn perp_like(market: Option<&Market>) -> Option<&Market> {
    market.filter(|market| matches!(market, Market::Perp(_) | Market::BuilderPerp(_)))
}

fn balances(data: &AccountData, markets: &Markets, hide_small: bool) -> TabView {
    let model = markets.model();
    let loading = *markets.load() != Load::Ready;
    let balances = get_balances(
        &data.account_state(),
        model.dexes(),
        loading,
        hide_small,
        None,
    );
    let mut caption = vec![Caption::HideSmall(hide_small)];
    let (perp, spot) = match balances {
        Balances::Ready {
            perp,
            spot,
            total_usd,
            is_empty,
        } => {
            caption.push(Caption::Text(Part::new(
                usd(NumInput::Str(&total_usd), false),
                Tone::Success,
            )));
            if is_empty {
                return TabView {
                    caption,
                    body: Body::Message(Tab::Balances.empty()),
                    select_all: None,
                };
            }
            (perp, spot)
        }
        Balances::Loading | Balances::Error => {
            return TabView {
                caption,
                body: Body::Message(Tab::Balances.loading()),
                select_all: None,
            };
        }
    };
    let mut rows = Vec::new();
    if !perp.is_empty() {
        rows.push(Row::Section(Part::new("Perpetuals", Tone::Brand)));
        rows.extend(perp.iter().map(|row| balance_row(row, model, markets)));
    }
    if !spot.is_empty() {
        rows.push(Row::Section(Part::new("Spot", Tone::Warning)));
        rows.extend(spot.iter().map(|row| balance_row(row, model, markets)));
    }
    TabView {
        caption,
        body: Body::Rows(rows),
        select_all: None,
    }
}

/// The spot row's PNL: `total × mid − entry notional`, when both are known.
fn spot_pnl(row: &BalanceRow, markets: &Markets) -> Option<(f64, f64)> {
    if row.kind == BalanceKind::Perp {
        return None;
    }
    let entry_ntl = to_number_or_zero(&row.entry_ntl);
    if entry_ntl == 0.0 {
        return None;
    }
    let mid = markets
        .ctx(&row.asset)
        .and_then(|ctx| ctx.mid_px.as_deref())
        .map_or(0.0, to_number_or_zero);
    if mid == 0.0 {
        return None;
    }
    let pnl = to_number_or_zero(&row.total) * mid - entry_ntl;
    Some((pnl, pnl / entry_ntl * 100.0))
}

fn balance_row(row: &BalanceRow, model: &MarketModel, markets: &Markets) -> Row {
    let token_decimals = model.token_named(&row.asset).map(|token| token.sz_decimals);
    let decimals = Some(get_balance_decimals(row, token_decimals));
    let asset = match &row.kind {
        BalanceKind::Outcome(outcome) => {
            let name = match &outcome.side {
                Some(side) => format!("{} · {side}", outcome.label),
                None => outcome.label.clone(),
            };
            Cell::strong(name, Tone::Default)
        }
        _ => {
            let cell = Cell::strong(asset_name(model, &row.asset), Tone::Default);
            match &row.dex_label {
                Some(dex) => cell.with_sub(dex.clone(), Tone::Muted),
                None => cell,
            }
        }
    };
    let pnl = match spot_pnl(row, markets) {
        Some((pnl, percent)) => {
            let plus = |value: f64| if value >= 0.0 { "+" } else { "" };
            Cell::text(
                format!(
                    "{}{} ({}{}%)",
                    plus(pnl),
                    usd(NumInput::Num(pnl), false),
                    plus(percent),
                    to_fixed_1(percent)
                ),
                if pnl >= 0.0 {
                    Tone::Success
                } else {
                    Tone::Error
                },
            )
        }
        None => Cell::text("—", Tone::Muted),
    };
    let has_available = Big::safe_opt(row.available.as_deref()).gt(&Big::zero());
    let mut actions = Vec::new();
    if has_available && let Some(transfer) = &row.transfer {
        actions.push(if transfer.to == Venue::Spot {
            "To Spot"
        } else {
            "To Perp"
        });
    }
    if has_available && row.kind == BalanceKind::Spot {
        actions.push("Swap");
    }
    if row.can_send && has_available {
        actions.push("Send");
    }
    Row::Data(vec![
        asset,
        Cell::text(
            token(row.available.as_deref().into(), decimals, None),
            Tone::Default,
        ),
        Cell::text(
            token(NumInput::Str(&row.total), decimals, None),
            Tone::Default,
        ),
        Cell::text(usd(NumInput::Str(&row.usd_value), false), Tone::Success),
        pnl,
        Cell::actions(&actions),
    ])
}

fn positions(data: &AccountData, markets: &Markets, writes: &Writes) -> TabView {
    let Some(positions) = data.positions() else {
        return TabView {
            caption: Vec::new(),
            body: Body::Message(Tab::Positions.loading()),
            select_all: None,
        };
    };
    let tpsl = build_tp_sl_orders_by_coin(data.open_orders().unwrap_or_default());
    let rows = positions
        .iter()
        .map(|position| {
            let info = tpsl
                .iter()
                .find(|(coin, _)| *coin == position.coin)
                .map(|(_, info)| *info);
            position_row(position, markets, info, writes)
        })
        .collect::<Vec<_>>();
    TabView {
        caption: vec![count_caption(rows.len(), "positions")],
        body: body(Tab::Positions, Some(rows)),
        select_all: None,
    }
}

fn position_row(
    p: &Position,
    markets: &Markets,
    tpsl: Option<TpSlOrderInfo>,
    writes: &Writes,
) -> Row {
    let model = markets.model();
    let market = model.market(&p.coin);
    let size = big_number(&p.szi).unwrap_or(f64::NAN);
    let long = size > 0.0;
    let sz_decimals = market.map(Market::sz_decimals);
    let price_decimals = market.map(Market::price_decimals);
    let mark = markets
        .ctx(&p.coin)
        .and_then(|ctx| ctx.mid_px.as_deref())
        .and_then(big_number)
        .unwrap_or(f64::NAN);
    let liq = p.liquidation_px.as_deref().and_then(big_number);
    let liq_near = liq.is_some_and(|liq| {
        mark.is_finite() && liq.is_finite() && (liq - mark).abs() / mark <= LIQ_WARNING_PROXIMITY
    });
    let pnl = big_number(&p.unrealized_pnl).unwrap_or(f64::NAN);
    let cum_funding = big_number(&p.cum_funding.since_open).unwrap_or(f64::NAN);
    // `cumFunding ? -cumFunding : null`: zero and NaN show no funding.
    let funding = (cum_funding != 0.0 && !cum_funding.is_nan()).then_some(-cum_funding);
    let pnl_tone = Tone::of(Some(pnl).filter(|pnl| pnl.is_finite()));
    // `canClose`: a perp with a size and a mark; TP/SL needs only the perp.
    let perp = market.filter(|m| m.perp().is_some());
    let busy = perp.is_some_and(|m| writes.busy_assets.contains(&m.asset_id().get()));
    let can_write = writes.enabled && !busy && perp.is_some();
    let close_action = (can_write && size != 0.0 && size.is_finite() && mark > 0.0)
        .then(|| RowAction::Close(p.coin.clone()));
    let tpsl_action = can_write.then(|| RowAction::TpSl(p.coin.clone()));
    let margin_kind = match p.leverage {
        ht_core::wire_account::Leverage::Isolated { .. } => "Isolated",
        ht_core::wire_account::Leverage::Cross { .. } => "Cross",
    };
    Row::Data(vec![
        Cell::strong(asset_name(model, &p.coin), Tone::Default)
            .with_side(long)
            .on_click(select_market(model, &p.coin)),
        Cell::strong(
            token(NumInput::Num(size.abs()), sz_decimals, Some(&p.coin)),
            Tone::Default,
        )
        .with_sub(
            format!("({})", usd(NumInput::Str(&p.position_value), false)),
            Tone::Muted,
        ),
        Cell::strong(usd(NumInput::Str(&p.margin_used), false), Tone::Default)
            .with_sub(margin_kind, Tone::Muted),
        Cell::text(
            price(NumInput::Str(&p.entry_px), price_decimals),
            Tone::Muted,
        ),
        Cell::strong(price(NumInput::Num(mark), price_decimals), Tone::Default),
        Cell::text(
            liquidation_price(p.liquidation_px.as_deref(), price_decimals),
            if liq_near { Tone::Error } else { Tone::Muted },
        ),
        Cell::text(usd(funding.into(), true), Tone::of(funding)),
        Cell::strong(usd(NumInput::Num(pnl), true), pnl_tone).with_sub(
            format!(
                "({})",
                format_percent(
                    LOCALE,
                    NumInput::Str(&p.return_on_equity),
                    NumberOpts::decimals(1)
                )
            ),
            pnl_tone,
        ),
        tpsl_cell(tpsl, price_decimals, can_write).on_click(tpsl_action),
        Cell::buttons(
            vec![(if busy { "Closing..." } else { "Close" }, close_action)],
            writes.off_reason(),
        ),
    ])
}

/// `renderTpSlContent`: both prices, one of them, or `Add`.
fn tpsl_cell(info: Option<TpSlOrderInfo>, price_decimals: Option<u32>, can_write: bool) -> Cell {
    let tp = info.and_then(|info| info.tp_price).filter(|px| *px != 0.0);
    let sl = info.and_then(|info| info.sl_price).filter(|px| *px != 0.0);
    let part = |value: f64, tone| Part::new(price(NumInput::Num(value), price_decimals), tone);
    let parts = match (tp, sl) {
        (Some(tp), Some(sl)) => vec![
            part(tp, Tone::Success),
            Part::new("/", Tone::Muted),
            part(sl, Tone::Error),
        ],
        (Some(tp), None) => vec![part(tp, Tone::Success)],
        (None, Some(sl)) => vec![part(sl, Tone::Error)],
        (None, None) if !can_write => return Cell::text("—", Tone::Muted),
        (None, None) => vec![Part::new("Add", Tone::Muted)],
    };
    // The web marks both prices with a pencil, one with a plus, and `Add` with a plus before it.
    let icon = match (tp, sl) {
        (Some(_), Some(_)) => None,
        (None, None) => Some(CellIcon::AddBefore),
        _ => Some(CellIcon::AddAfter),
    };
    let cell = Cell {
        parts,
        icon: icon.filter(|_| can_write),
        ..Cell::text("", Tone::Default)
    };
    if tp.is_some() && sl.is_some() {
        cell.with_tooltip("Edit TP/SL")
    } else {
        cell.with_tooltip("Add TP/SL")
    }
}

fn open_orders(data: &AccountData, markets: &Markets, writes: &Writes) -> TabView {
    let Some(orders) = data.open_orders() else {
        return TabView {
            caption: cancel_captions(None, None),
            body: Body::Message(Tab::OpenOrders.loading()),
            select_all: None,
        };
    };
    let model = markets.model();
    let rows = orders
        .iter()
        .map(|order| order_row(order, model, writes))
        .collect::<Vec<_>>();
    let known = |order: &&FrontendOpenOrder| model.market(&order.coin).is_some();
    let cancelling = |order: &&FrontendOpenOrder| writes.cancelling.contains(&order.oid);
    let selected: Vec<&FrontendOpenOrder> = orders
        .iter()
        .filter(|order| writes.selected.contains(&order.oid))
        .collect();
    let mut caption = vec![count_caption(orders.len(), "orders")];
    if !selected.is_empty() {
        caption.push(count_caption(selected.len(), "selected"));
    }
    // `disableCancelAll`: nothing to cancel, a cancel already going, or an order of an unknown
    // coin.
    let all_known = orders.iter().all(|order| known(&order));
    let cancel_all = writes.enabled
        && !orders.is_empty()
        && all_known
        && !orders.iter().any(|order| cancelling(&order));
    // `disableCancelSelected`, and `handleCancel`'s `fresh`: what is ticked and not already being
    // canceled, all of known coins. With every ticked order being canceled it reads
    // `Canceling...`.
    let fresh: Vec<&&FrontendOpenOrder> = selected.iter().filter(|o| !cancelling(o)).collect();
    let cancel_selected = writes.enabled && !fresh.is_empty() && selected.iter().all(known);
    caption.extend(cancel_captions(
        cancel_selected.then_some(RowAction::CancelSelected),
        cancel_all.then_some(RowAction::CancelAll),
    ));
    if !selected.is_empty() && fresh.is_empty() {
        let at = caption.len() - 2;
        caption[at] = Caption::Action("Canceling...", None);
    }
    TabView {
        caption,
        body: body(Tab::OpenOrders, Some(rows)),
        select_all: Some(SelectAll {
            checked: !selected.is_empty() && selected.len() == orders.len(),
            indeterminate: !selected.is_empty() && selected.len() < orders.len(),
            enabled: writes.enabled && !orders.is_empty(),
        }),
    }
}

fn order_row(order: &FrontendOpenOrder, model: &MarketModel, writes: &Writes) -> Row {
    let coin_decimals = model.coin_decimals(&order.coin);
    let sz_decimals = coin_decimals.map(|d| d.sz_decimals);
    let price_decimals = coin_decimals.map(|d| d.price_decimals);
    let cancelling = writes.cancelling.contains(&order.oid);
    let config = get_order_type_config(order);
    let mut kind = Vec::new();
    match config.trigger_label {
        Some(TriggerLabel::Stop) => kind.push(Part::new("Stop", Tone::Warning)),
        Some(TriggerLabel::TakeProfit) => kind.push(Part::new("Take Profit", Tone::Success)),
        None => {}
    }
    kind.push(Part::new(
        match config.execution_label {
            ExecutionLabel::Market => "Market",
            ExecutionLabel::Limit => "Limit",
        },
        Tone::Default,
    ));
    if config.reduce_only {
        kind.push(Part::new("RO", Tone::Muted));
    }
    let offset = local_offset(order.timestamp);
    let order_price = if is_market_trigger_order(order) {
        "Market".to_owned()
    } else {
        price(NumInput::Str(&order.limit_px), price_decimals)
    };
    let size = if is_close_position_order(order) {
        Cell::strong("Close Position", Tone::Muted)
    } else {
        Cell::strong(
            token(
                NumInput::Str(&order.orig_sz),
                sz_decimals,
                Some(&order.coin),
            ),
            Tone::Default,
        )
        .with_sub(
            format!("({})", usd(get_order_value(order).into(), false)),
            Tone::Muted,
        )
    };
    let trigger = if order.trigger_condition.is_empty() {
        FALLBACK
    } else {
        order.trigger_condition.as_str()
    };
    let toggle = (writes.enabled && !cancelling).then_some(RowAction::ToggleOrder(order.oid));
    Row::Data(vec![
        Cell::check(writes.selected.contains(&order.oid), toggle),
        Cell::text(date_time(order.timestamp, offset), Tone::Muted),
        Cell::strong(asset_name(model, &order.coin), Tone::Default)
            .with_side(order.side == "B")
            .on_click(select_market(model, &order.coin)),
        Cell {
            parts: kind,
            ..Cell::text("", Tone::Default)
        },
        Cell::strong(order_price, Tone::Default),
        size,
        Cell::text(trigger, Tone::Muted),
        Cell::buttons(
            vec![(
                if cancelling { "Canceling..." } else { "Cancel" },
                (writes.enabled && !cancelling && model.market(&order.coin).is_some()).then(|| {
                    RowAction::Cancel {
                        coin: order.coin.clone(),
                        oid: order.oid,
                    }
                }),
            )],
            writes.off_reason(),
        ),
    ])
}

fn twaps(data: &AccountData, markets: &Markets, writes: &Writes, now_ms: u64) -> TabView {
    let Some(states) = data.twap_states() else {
        return TabView {
            caption: Vec::new(),
            body: Body::Message(Tab::Twap.loading()),
            select_all: None,
        };
    };
    let mut states: Vec<&(u64, TwapState)> = states.iter().collect();
    states.sort_by_key(|(_, state)| std::cmp::Reverse(state.timestamp));
    let rows = states
        .iter()
        .map(|(twap_id, state)| twap_row(*twap_id, state, markets.model(), writes, now_ms))
        .collect::<Vec<_>>();
    TabView {
        caption: vec![count_caption(rows.len(), "active")],
        body: body(Tab::Twap, Some(rows)),
        select_all: None,
    }
}

/// `getAvgPrice`: notional over size, `None` for a zero or unreadable size.
fn avg_price(notional: &str, size: &str) -> Option<f64> {
    let (ntl, sz) = (Big::to_big(notional)?, Big::to_big(size)?);
    if sz.is_zero() {
        return None;
    }
    ntl.div(&sz).map(|avg| avg.to_number())
}

fn twap_row(
    twap_id: u64,
    state: &TwapState,
    model: &MarketModel,
    writes: &Writes,
    now_ms: u64,
) -> Row {
    let is_buy = state.side == "B";
    let market = model.market(&state.coin);
    let sz_decimals = decimals(market.map(Market::sz_decimals));
    let amount = |value: NumInput| {
        format_number(
            LOCALE,
            value,
            NumberOpts {
                decimals: sz_decimals,
                ..NumberOpts::default()
            },
        )
    };
    let total = big_number(&state.sz).unwrap_or(f64::NAN);
    let executed = big_number(&state.executed_sz).unwrap_or(0.0);
    let total_ms = state.minutes.saturating_mul(60_000);
    let elapsed = now_ms.saturating_sub(state.timestamp).min(total_ms);
    let cancel = (writes.enabled && !writes.cancelling_twap && market.is_some()).then(|| {
        RowAction::CancelTwap {
            coin: state.coin.clone(),
            twap_id,
        }
    });
    Row::Data(vec![
        Cell::strong(asset_name(model, &state.coin), Tone::Default)
            .with_side(is_buy)
            .on_click(select_market(model, &state.coin)),
        Cell::text(amount(NumInput::Num(total)), Tone::Default),
        Cell::text(
            amount(NumInput::Num(executed)),
            if is_buy { Tone::Success } else { Tone::Error },
        ),
        Cell::text(
            price(
                avg_price(&state.executed_ntl, &state.executed_sz).into(),
                market.map(Market::price_decimals),
            ),
            Tone::Default,
        ),
        Cell::text(
            format!("{} / {}", clock_duration(elapsed), duration(state.minutes)),
            Tone::Default,
        ),
        Cell::text(if state.reduce_only { "Yes" } else { "No" }, Tone::Default),
        Cell::text(
            date_time_seconds(state.timestamp, local_offset(state.timestamp)),
            Tone::Default,
        ),
        Cell::buttons(vec![("Cancel", cancel)], writes.off_reason()),
    ])
}

fn trade_history(data: &AccountData, markets: &Markets) -> TabView {
    let Some(fills) = data.fills() else {
        return TabView {
            caption: Vec::new(),
            body: Body::Message(Tab::TradeHistory.loading()),
            select_all: None,
        };
    };
    let mut fills: Vec<&UserFill> = fills.iter().take(MAX_HISTORY_ROWS).collect();
    fills.sort_by_key(|fill| std::cmp::Reverse(fill.time));
    let model = markets.model();
    let rows = fills
        .iter()
        .map(|fill| fill_row(fill, model))
        .collect::<Vec<_>>();
    TabView {
        caption: vec![count_caption(rows.len(), "trades")],
        body: body(Tab::TradeHistory, Some(rows)),
        select_all: None,
    }
}

fn fill_row(fill: &UserFill, model: &MarketModel) -> Row {
    let coin_decimals = model.coin_decimals(&fill.coin);
    let fee = to_number(&fill.fee);
    let closed_pnl = to_number(&fill.closed_pnl);
    let pnl = match closed_pnl {
        Some(pnl) if pnl != 0.0 => Cell::text(usd(NumInput::Num(pnl), true), Tone::of(Some(pnl))),
        _ => Cell::text(FALLBACK, Tone::Muted),
    };
    // Upper case, as the web's `uppercase` class shows it.
    let kind = match &fill.liquidation {
        Some(_) => Cell::text("LIQUIDATED", Tone::Error),
        None => Cell::text(fill.dir.to_uppercase(), Tone::Default),
    };
    Row::Data(vec![
        Cell::strong(asset_name(model, &fill.coin), Tone::Default)
            .with_side(fill.side == "B")
            .on_click(select_market(model, &fill.coin)),
        kind,
        Cell::text(
            price(
                NumInput::Str(&fill.px),
                coin_decimals.map(|d| d.price_decimals),
            ),
            Tone::Default,
        ),
        Cell::text(
            format_number(
                LOCALE,
                NumInput::Str(&fill.sz),
                NumberOpts {
                    decimals: decimals(coin_decimals.map(|d| d.sz_decimals)),
                    ..NumberOpts::default()
                },
            ),
            Tone::Default,
        ),
        Cell::text(
            token(NumInput::Str(&fill.fee), None, Some(&fill.fee_token)),
            Tone::of(fee),
        ),
        pnl,
        Cell::text(
            date_time_short(fill.time, local_offset(fill.time)),
            Tone::Muted,
        )
        .with_icon(CellIcon::OpenAfter)
        .on_click(Some(RowAction::OpenExplorer {
            hash: fill.hash.clone(),
        })),
    ])
}

/// `getExplorerTxUrl` with its default chain, Arbitrum, as the web links a fill's time.
pub fn explorer_tx_url(hash: &str) -> String {
    format!("https://arbiscan.io/tx/{hash}")
}

fn funding_history(data: &AccountData, markets: &Markets) -> TabView {
    let Some(fundings) = data.fundings() else {
        return TabView {
            caption: Vec::new(),
            body: Body::Message(Tab::FundingHistory.loading()),
            select_all: None,
        };
    };
    let mut updates: Vec<&FundingPayment> = fundings.iter().take(MAX_HISTORY_ROWS).collect();
    updates.sort_by_key(|update| std::cmp::Reverse(update.time));
    let total: f64 = updates
        .iter()
        .map(|update| to_number_or_zero(&update.usdc))
        .sum();
    let model = markets.model();
    let rows = updates
        .iter()
        .map(|update| funding_row(update, model))
        .collect::<Vec<_>>();
    TabView {
        caption: vec![Caption::Text(Part::new(
            usd(NumInput::Num(total), true),
            Tone::of(Some(total)),
        ))],
        body: body(Tab::FundingHistory, Some(rows)),
        select_all: None,
    }
}

fn funding_row(update: &FundingPayment, model: &MarketModel) -> Row {
    let market = model.market(&update.coin);
    let short_name = match perp_like(market) {
        Some(Market::Perp(perp) | Market::BuilderPerp(perp)) => Some(perp.short_name.as_str()),
        _ => None,
    };
    let szi = to_number(&update.szi);
    let rate = to_number(&update.funding_rate);
    let usdc = to_number(&update.usdc);
    Row::Data(vec![
        Cell::strong(asset_name(model, &update.coin), Tone::Default)
            .on_click(select_market(model, &update.coin)),
        Cell::text(
            token(
                szi.map(f64::abs).into(),
                market.map(Market::sz_decimals),
                short_name,
            ),
            Tone::Default,
        ),
        Cell::text(
            format_percent(
                LOCALE,
                rate.into(),
                NumberOpts {
                    min_fraction_digits: Some(4),
                    max_fraction_digits: Some(4),
                    ..NumberOpts::default()
                },
            ),
            Tone::of(rate),
        ),
        Cell::text(token(usdc.into(), None, Some("USDC")), Tone::of(usdc)),
        Cell::text(
            date_time_short(update.time, local_offset(update.time)),
            Tone::Muted,
        ),
    ])
}

fn order_history(data: &AccountData, markets: &Markets) -> TabView {
    let Some(history) = data.order_history() else {
        return TabView {
            caption: Vec::new(),
            body: Body::Message(Tab::OrderHistory.loading()),
            select_all: None,
        };
    };
    // Sorted, then cut to the newest 200, as the web does here (Trade History cuts first).
    let mut entries: Vec<&HistoricalOrder> = history.iter().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.status_timestamp));
    entries.truncate(MAX_HISTORY_ROWS);
    let model = markets.model();
    let rows = entries
        .iter()
        .map(|entry| history_row(entry, model))
        .collect::<Vec<_>>();
    TabView {
        caption: vec![count_caption(rows.len(), "orders")],
        body: body(Tab::OrderHistory, Some(rows)),
        select_all: None,
    }
}

/// `formatOrderHistoryStatus`: Hyperliquid's status, except a settled outcome's cancel.
pub fn order_history_status(status: &str) -> &str {
    match status {
        "outcomeSettledCanceled" => "Canceled: Market settled",
        other => other,
    }
}

/// CSS `text-transform: capitalize`: each word's first letter upper case.
pub fn capitalize(text: &str) -> String {
    let mut word_start = true;
    text.chars()
        .map(|c| {
            let out = if word_start {
                c.to_uppercase().next().unwrap_or(c)
            } else {
                c
            };
            word_start = c.is_whitespace();
            out
        })
        .collect()
}

fn history_row(entry: &HistoricalOrder, model: &MarketModel) -> Row {
    let order = &entry.order;
    let coin_decimals = model.coin_decimals(&order.coin);
    Row::Data(vec![
        Cell::text(
            date_time(order.timestamp, local_offset(order.timestamp)),
            Tone::Muted,
        ),
        Cell::strong(asset_name(model, &order.coin), Tone::Default)
            .with_side(order.side == "B")
            .on_click(select_market(model, &order.coin)),
        Cell::text(capitalize(&order.order_type), Tone::Default),
        Cell::text(
            price(
                NumInput::Str(&order.limit_px),
                coin_decimals.map(|d| d.price_decimals),
            ),
            Tone::Default,
        ),
        Cell::text(
            token(
                NumInput::Str(&order.orig_sz),
                coin_decimals.map(|d| d.sz_decimals),
                None,
            ),
            Tone::Default,
        ),
        Cell::text(
            capitalize(order_history_status(&entry.status)),
            Tone::Default,
        ),
        Cell::text(
            date_time(entry.status_timestamp, local_offset(entry.status_timestamp)),
            Tone::Muted,
        ),
    ])
}
