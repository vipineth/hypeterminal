//! The account panels' writes, as the web's `positions-tab.tsx`, `orders-tab.tsx`,
//! `position-limit-close-modal.tsx` and `position-tpsl-modal.tsx` make them: market close,
//! reverse, limit close, position TP/SL, cancel, cancel all and TWAP cancel. Each goes through
//! [`Trading::submit`], like the order ticket.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::account::{
    TriggerReferenceSource, build_tp_sl_orders_by_coin, check_trigger, is_positive,
    truncate_decimals,
};
use ht_core::big::{Big, js_number_to_fixed};
use ht_core::display::{
    Locale, NumInput, NumberOpts, PriceOpts, SignDisplay, TokenOpts, format_percent, format_price,
    format_token, format_usd,
};
use ht_core::market::Market;
use ht_core::order_form::trigger_message;
use ht_core::order_format::{Side, TpSl};
use ht_core::order_plan::{LimitClose, MarketClose, OrderIntent, Plan, PositionTpSl, build_plan};
use ht_core::signing::{Address, CancelAction, CancelWire, L1Action, TwapCancelAction};

use super::ticket::{accept_number, is_number_text};
use super::{Held, Reading, Stamp, Submission, Trading};
use crate::markets::Markets;
use crate::positions::RowAction;
use crate::settings::Preferences;
use crate::user::AccountData;

const LOCALE: Locale = Locale::EnUs;

pub fn run(
    action: &RowAction,
    trading: &Entity<Trading>,
    data: &Entity<AccountData>,
    markets: &Entity<Markets>,
    window: &mut Window,
    cx: &mut App,
) {
    // Rows of a watched account never offer writes; this guards a stale click too.
    let Some(account) = data.read(cx).connected_address() else {
        return;
    };
    match action {
        RowAction::Close(coin) => {
            let Some(position) = OpenPosition::read(coin, data, markets, cx) else {
                return;
            };
            let bound = Bound::new(account, position, data, markets);
            let trading = trading.clone();
            let dialog = cx.new(|cx| CloseDialog::new(bound, trading, window, cx));
            let title: SharedString = format!("Close {coin}").into();
            window.open_dialog(cx, move |modal, _, _| {
                modal.title(title.clone()).w(px(400.)).child(dialog.clone())
            });
        }
        RowAction::TpSl(coin) => {
            let Some(position) = OpenPosition::read(coin, data, markets, cx) else {
                return;
            };
            let bound = Bound::new(account, position, data, markets);
            let trading = trading.clone();
            let dialog = cx.new(|cx| TpSlDialog::new(bound, trading, window, cx));
            window.open_dialog(cx, move |modal, _, _| {
                modal
                    .title("Manage TP/SL")
                    .w(px(400.))
                    .child(dialog.clone())
            });
        }
        RowAction::Cancel { coin, oid } => {
            if let Some(submission) = cancel(&[(coin.as_str(), *oid)], markets.read(cx)) {
                trading.update(cx, |trading, cx| trading.submit(submission, cx));
            }
        }
        RowAction::CancelTwap { coin, twap_id } => {
            if let Some(submission) = twap_cancel(coin, *twap_id, markets.read(cx)) {
                trading.update(cx, |trading, cx| trading.submit(submission, cx));
            }
        }
        // The panel handles these itself.
        RowAction::SelectMarket(_)
        | RowAction::OpenExplorer { .. }
        | RowAction::ToggleOrder(_)
        | RowAction::ToggleAllOrders
        | RowAction::CancelSelected => {}
        RowAction::CancelAll => {
            let orders: Vec<(String, u64)> = data
                .read(cx)
                .open_orders()
                .unwrap_or_default()
                .iter()
                .map(|order| (order.coin.clone(), order.oid))
                .collect();
            let orders: Vec<(&str, u64)> = orders.iter().map(|(c, o)| (c.as_str(), *o)).collect();
            if let Some(submission) = cancel(&orders, markets.read(cx)) {
                trading.update(cx, |trading, cx| trading.submit(submission, cx));
            }
        }
    }
}

/// `twapCancel` with `{ a: assetId, t: twapId }`; nothing when the coin has no asset id.
pub fn twap_cancel(coin: &str, twap_id: u64, markets: &Markets) -> Option<Submission> {
    let asset = markets.model().market(coin)?.asset_id().get();
    Some(Submission {
        action: L1Action::TwapCancel(TwapCancelAction { asset, twap_id }),
        reading: Reading::TwapCancel,
    })
}

/// `getOrderCancels`: nothing when any coin has no asset id.
pub fn cancel(orders: &[(&str, u64)], markets: &Markets) -> Option<Submission> {
    if orders.is_empty() {
        return None;
    }
    let cancels = orders
        .iter()
        .map(|(coin, oid)| {
            let asset = markets.model().market(coin)?.asset_id().get();
            Some(CancelWire { asset, oid: *oid })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Submission {
        action: L1Action::Cancel(CancelAction {
            cancels,
            fast: false,
        }),
        reading: Reading::Cancel {
            oids: orders.iter().map(|(_, oid)| *oid).collect(),
        },
    })
}

/// A connected account's position, read when its row's action is clicked: the web's
/// `ClosePositionData`, `LimitClosePositionData` and `TpSlPositionData` in one.
#[derive(Debug, Clone)]
pub struct OpenPosition {
    pub coin: String,
    pub market: Market,
    pub is_long: bool,
    /// `|szi|` as the exchange wrote it.
    pub size: String,
    pub entry_px: f64,
    /// The book mid (`allMids`), which closes price against.
    pub mid_px: String,
    pub unrealized_pnl: f64,
    pub roe: String,
    pub tp_price: Option<f64>,
    pub sl_price: Option<f64>,
}

fn number(text: &str) -> f64 {
    Big::parse(text).map_or(f64::NAN, |big| big.to_number())
}

impl OpenPosition {
    pub fn read(
        coin: &str,
        data: &Entity<AccountData>,
        markets: &Entity<Markets>,
        cx: &App,
    ) -> Option<Self> {
        let data = data.read(cx);
        let markets = markets.read(cx);
        let position = data.positions()?.into_iter().find(|p| p.coin == coin)?;
        let market = markets.model().market(coin)?.clone();
        market.perp()?;
        let szi = number(&position.szi);
        let mid_px = markets.ctx(coin)?.mid_px.clone()?;
        // `canClose`: a size and a mark.
        if szi == 0.0 || !szi.is_finite() || !is_positive(&mid_px) {
            return None;
        }
        let tpsl = build_tp_sl_orders_by_coin(data.open_orders().unwrap_or_default());
        let info = tpsl.iter().find(|(c, _)| c == coin).map(|(_, info)| *info);
        Some(Self {
            coin: coin.to_owned(),
            is_long: szi > 0.0,
            size: position.szi.trim_start_matches('-').to_owned(),
            entry_px: number(&position.entry_px),
            mid_px,
            unrealized_pnl: number(&position.unrealized_pnl),
            roe: position.return_on_equity.clone(),
            tp_price: info.and_then(|info| info.tp_price).filter(|px| *px > 0.0),
            sl_price: info.and_then(|info| info.sl_price).filter(|px| *px > 0.0),
            market,
        })
    }

    fn size_number(&self) -> f64 {
        number(&self.size)
    }

    /// `buildClosePositionDescription`.
    pub fn close_description(&self) -> String {
        let size = format_token(
            LOCALE,
            NumInput::Str(&self.size),
            TokenOpts {
                number: NumberOpts::decimals(self.market.sz_decimals().min(100) as u8),
                symbol: Some(&self.coin),
            },
        );
        let pnl = format_usd(
            LOCALE,
            NumInput::Num(self.unrealized_pnl),
            NumberOpts {
                sign_display: Some(SignDisplay::ExceptZero),
                ..NumberOpts::default()
            },
        );
        let roe = format_percent(LOCALE, NumInput::Str(&self.roe), NumberOpts::decimals(1));
        format!("{size} · {pnl} ({roe})")
    }

    fn price_text(&self, value: f64) -> String {
        format_price(
            LOCALE,
            NumInput::Num(value),
            PriceOpts {
                number: NumberOpts::decimals(self.market.price_decimals().min(100) as u8),
                trim_zeros: None,
            },
        )
    }
}

/// A dialog's position, bound to the account and coin it opened on. The dialog shows the
/// position as it was read; a press re-reads it and sends only if it still matches what the
/// user saw. The web sends from the snapshot it took on open.
pub struct Bound {
    account: Address,
    position: OpenPosition,
    data: Entity<AccountData>,
    markets: Entity<Markets>,
    /// Why the last press sent nothing.
    stale: Option<String>,
}

impl Bound {
    fn new(
        account: Address,
        position: OpenPosition,
        data: &Entity<AccountData>,
        markets: &Entity<Markets>,
    ) -> Self {
        Self {
            account,
            position,
            data: data.clone(),
            markets: markets.clone(),
            stale: None,
        }
    }

    /// The live position to send for, priced at the mid of this moment, when its account, side
    /// and size are the ones on screen. Otherwise nothing: the screen takes the live position, if
    /// any, and says why, so the next press confirms what the user now sees.
    /// What a write built now is for.
    fn held(&self) -> Held {
        Held {
            data: self.data.clone(),
            account: self.account,
            coin: self.position.coin.clone(),
            is_long: self.position.is_long,
            size: self.position.size.clone(),
        }
    }

    fn confirm(&mut self, cx: &App) -> Option<OpenPosition> {
        let coin = self.position.coin.clone();
        let live = (self.data.read(cx).connected_address() == Some(self.account))
            .then(|| OpenPosition::read(&coin, &self.data, &self.markets, cx))
            .flatten();
        let Some(live) = live else {
            self.stale = Some(
                if self.data.read(cx).connected_address() == Some(self.account) {
                    format!("There is no {coin} position now. Nothing was sent.")
                } else {
                    "The connected account changed. Nothing was sent.".to_owned()
                },
            );
            return None;
        };
        let same_size = Big::parse(&live.size).ok() == Big::parse(&self.position.size).ok();
        if live.is_long != self.position.is_long || !same_size {
            let side = if live.is_long { "Long" } else { "Short" };
            self.stale = Some(format!(
                "The {coin} position changed to {side} {} {coin}. Nothing was sent: check it \
                 and press again.",
                live.size
            ));
            self.position = live;
            return None;
        }
        self.stale = None;
        self.position = live.clone();
        Some(live)
    }
}

fn stale_note(id: &'static str, text: Option<&String>, cx: &App) -> Option<impl IntoElement> {
    text.map(|text| {
        div()
            .id(id)
            .aria_label(SharedString::from(text.clone()))
            .test_support()
            .text_xs()
            .text_color(cx.theme().danger)
            .child(text.clone())
    })
}

/// A plan from a position row, read as `Reading::Row`.
fn row_submission(
    market: &Market,
    intent: &OrderIntent,
    stamp: &Stamp,
    (title, partial): (Option<String>, Option<String>),
    description: Option<String>,
    failure: &str,
) -> Option<Submission> {
    let Plan::Orders(orders) = build_plan(market, intent).ok()? else {
        return None;
    };
    let reading = Reading::Row {
        asset: market.asset_id().get(),
        held: None,
        title,
        partial,
        description,
        failure: failure.to_owned(),
        legs: orders.legs(),
        sizes: orders
            .orders
            .iter()
            .map(|order| order.size.as_str().to_owned())
            .collect(),
    };
    Some(Submission {
        action: Plan::Orders(orders).into_action(&stamp.plan_id, stamp.builder.clone()),
        reading,
    })
}

/// The slippage setting, for market closes.
fn slippage_bps(cx: &mut App) -> f64 {
    Preferences::for_app(cx).read(cx).settings().slippage_bps()
}

/// `submitCloseOrReverse`: a market close, or a reverse when the market is listed.
pub fn close_submission(
    position: &OpenPosition,
    reverse: bool,
    slippage_bps: f64,
    stamp: &Stamp,
) -> Option<Submission> {
    if reverse && position.market.is_delisted() {
        return None;
    }
    let close = MarketClose {
        size: position.size.clone(),
        is_long: position.is_long,
        mark_px: position.mid_px.clone(),
        slippage_bps,
    };
    let coin = &position.coin;
    let (intent, title, partial, failure) = if reverse {
        (
            OrderIntent::Reverse(close),
            format!("Position reversed — {coin}"),
            format!("Reverse partially filled — {coin}"),
            "Failed to reverse position",
        )
    } else {
        (
            OrderIntent::MarketClose(close),
            format!("Position closed — {coin}"),
            format!("Position partially closed — {coin}"),
            "Failed to close position",
        )
    };
    row_submission(
        &position.market,
        &intent,
        stamp,
        (Some(title), Some(partial)),
        Some(position.close_description()),
        failure,
    )
}

/// `PositionLimitCloseModal`'s submit.
pub fn limit_close_submission(
    position: &OpenPosition,
    price: &str,
    size: &str,
    stamp: &Stamp,
) -> Option<Submission> {
    row_submission(
        &position.market,
        &OrderIntent::LimitClose(LimitClose {
            size: size.to_owned(),
            is_long: position.is_long,
            price: price.to_owned(),
        }),
        stamp,
        (
            Some(format!("Limit close order placed — {}", position.coin)),
            None,
        ),
        None,
        "Failed to place limit close order",
    )
}

/// `PositionTpSlModal`'s submit. A good reply shows no toast on the web.
pub fn tpsl_submission(
    position: &OpenPosition,
    tp: &str,
    sl: &str,
    stamp: &Stamp,
) -> Option<Submission> {
    row_submission(
        &position.market,
        &OrderIntent::PositionTpSl(PositionTpSl {
            is_long: position.is_long,
            tp_price: is_positive(tp).then(|| tp.to_owned()),
            sl_price: is_positive(sl).then(|| sl.to_owned()),
        }),
        stamp,
        (None, None),
        None,
        "Failed to update TP/SL orders",
    )
}

/// A numeric field that refuses anything but digits and one point.
fn number_input(
    id_decimals: usize,
    value: String,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut state = InputState::new(window, cx)
            .placeholder("0.00")
            .validate(move |text, _| {
                is_number_text(text) && accept_number("", text, id_decimals) == text
            });
        state.set_value(value, window, cx);
        state
    })
}

fn info_row(label: &'static str, value: String, color: Option<Hsla>, cx: &App) -> Div {
    h_flex()
        .justify_between()
        .text_xs()
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(
            div()
                .when_some(color, |div, color| div.text_color(color))
                .child(value),
        )
}

fn pnl_color(value: f64, cx: &App) -> Hsla {
    if value >= 0.0 {
        cx.theme().success
    } else {
        cx.theme().danger
    }
}

/// Market close, reverse and limit close for one position.
pub struct CloseDialog {
    bound: Bound,
    trading: Entity<Trading>,
    price: Entity<InputState>,
    size: Entity<InputState>,
    _observers: Vec<Subscription>,
}

impl CloseDialog {
    fn new(
        bound: Bound,
        trading: Entity<Trading>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let position = &bound.position;
        let price_decimals = position.market.price_decimals() as usize;
        let sz_decimals = position.market.sz_decimals();
        let price = number_input(
            12,
            js_number_to_fixed(number(&position.mid_px), price_decimals as u32),
            window,
            cx,
        );
        let size = number_input(
            sz_decimals as usize,
            truncate_decimals(&position.size, sz_decimals),
            window,
            cx,
        );
        Self {
            _observers: vec![
                cx.observe(&price, |_, _, cx| cx.notify()),
                cx.observe(&size, |_, _, cx| cx.notify()),
            ],
            bound,
            trading,
            price,
            size,
        }
    }

    /// `priceValid && sizeValid`: a positive price and a size up to the position's.
    fn limit_ready(&self, cx: &App) -> bool {
        let price = self.price.read(cx).value().to_string();
        let size = self.size.read(cx).value().to_string();
        let size_n = number(&size);
        is_positive(&price) && is_positive(&size) && size_n <= self.bound.position.size_number()
    }

    /// Builds the write for the live position, or shows why there is none.
    fn send(
        &mut self,
        build: impl FnOnce(&OpenPosition, &Stamp, &mut App) -> Option<Submission>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(position) = self.bound.confirm(cx) else {
            cx.notify();
            return;
        };
        let stamp = self.trading.read(cx).stamp(cx);
        let Some(submission) = build(&position, &stamp, cx) else {
            return;
        };
        let submission = submission.held(self.bound.held());
        window.close_dialog(cx);
        self.trading
            .update(cx, |trading, cx| trading.submit(submission, cx));
    }
}

impl Render for CloseDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.bound.position;
        let theme = cx.theme().clone();
        let side = if p.is_long { "Long" } else { "Short" };
        let busy = self
            .trading
            .read(cx)
            .busy_assets()
            .contains(&p.market.asset_id().get());
        let limit_ready = self.limit_ready(cx) && !busy;
        v_flex()
            .id("close-dialog")
            .test_support()
            .gap_3()
            .children(stale_note("close-stale", self.bound.stale.as_ref(), cx))
            .child(
                v_flex()
                    .gap_1()
                    .child(info_row(
                        "Size",
                        format!("{side} {} {}", p.size, p.coin),
                        None,
                        cx,
                    ))
                    .child(info_row("Entry Price", p.price_text(p.entry_px), None, cx))
                    .child(info_row(
                        "Mark Price",
                        p.price_text(number(&p.mid_px)),
                        Some(theme.warning),
                        cx,
                    ))
                    .child(info_row(
                        "Unrealized P&L",
                        p.close_description(),
                        Some(pnl_color(p.unrealized_pnl, cx)),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("close-market")
                            .small()
                            .flex_1()
                            .outline()
                            .label("Market Close")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send(
                                    |position, stamp, cx| {
                                        let slippage = slippage_bps(cx);
                                        close_submission(position, false, slippage, stamp)
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new("close-reverse")
                            .small()
                            .flex_1()
                            .outline()
                            .label("Reverse")
                            .disabled(busy || p.market.is_delisted())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send(
                                    |position, stamp, cx| {
                                        let slippage = slippage_bps(cx);
                                        close_submission(position, true, slippage, stamp)
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Limit Close"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child("Price"),
                                    )
                                    .child(Input::new(&self.price).id("limit-close-price").small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child("Size"),
                                            )
                                            .child(
                                                Button::new("limit-close-max")
                                                    .link()
                                                    .xsmall()
                                                    .label("Max")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            let position = &this.bound.position;
                                                            let size = truncate_decimals(
                                                                &position.size,
                                                                position.market.sz_decimals(),
                                                            );
                                                            this.size.update(cx, |input, cx| {
                                                                input.set_value(size, window, cx)
                                                            });
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(Input::new(&self.size).id("limit-close-size").small()),
                            ),
                    )
                    .child(
                        Button::new("limit-close-submit")
                            .small()
                            .primary()
                            .label("Place Limit Close")
                            .disabled(!limit_ready)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.limit_ready(cx) {
                                    return;
                                }
                                let price = this.price.read(cx).value().to_string();
                                let size = this.size.read(cx).value().to_string();
                                this.send(
                                    |position, stamp, _| {
                                        limit_close_submission(position, &price, &size, stamp)
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
    }
}

/// `getPositionTriggerError` against the live mark.
fn trigger_error(
    position: &OpenPosition,
    price: &str,
    tpsl: TpSl,
    mark: Option<&str>,
) -> Option<&'static str> {
    let mark = mark?;
    if !is_positive(price) {
        return None;
    }
    let side = if position.is_long {
        Side::Buy
    } else {
        Side::Sell
    };
    let verdict = check_trigger(price, mark, side, tpsl, position.market.sz_decimals()).ok()?;
    trigger_message(verdict, tpsl, side, TriggerReferenceSource::Mark)
}

/// Take profit and stop loss on a whole position.
pub struct TpSlDialog {
    bound: Bound,
    trading: Entity<Trading>,
    tp: Entity<InputState>,
    sl: Entity<InputState>,
    _observers: Vec<Subscription>,
}

impl TpSlDialog {
    fn new(
        bound: Bound,
        trading: Entity<Trading>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let position = &bound.position;
        let decimals = position.market.price_decimals();
        let existing = |price: Option<f64>| {
            price.map_or_else(String::new, |price| js_number_to_fixed(price, decimals))
        };
        let tp = number_input(12, existing(position.tp_price), window, cx);
        let sl = number_input(12, existing(position.sl_price), window, cx);
        Self {
            _observers: vec![
                cx.observe(&tp, |_, _, cx| cx.notify()),
                cx.observe(&sl, |_, _, cx| cx.notify()),
                cx.observe(&bound.markets, |_, _, cx| cx.notify()),
            ],
            bound,
            trading,
            tp,
            sl,
        }
    }

    /// `useLiveMarkPx`: the asset context's mark.
    fn mark(&self, cx: &App) -> Option<String> {
        self.bound
            .markets
            .read(cx)
            .ctx(&self.bound.position.coin)
            .and_then(|ctx| ctx.mark_px.clone())
            .filter(|px| is_positive(px))
    }

    /// The TP and SL errors, then why Confirm is off.
    fn check(
        &self,
        cx: &App,
    ) -> (
        Option<&'static str>,
        Option<&'static str>,
        Option<&'static str>,
    ) {
        let tp = self.tp.read(cx).value().to_string();
        let sl = self.sl.read(cx).value().to_string();
        let mark = self.mark(cx);
        let position = &self.bound.position;
        let tp_error = trigger_error(position, &tp, TpSl::Tp, mark.as_deref());
        let sl_error = trigger_error(position, &sl, TpSl::Sl, mark.as_deref());
        let blocked = if mark.is_none() {
            Some("Waiting for live mark price")
        } else if !is_positive(&tp) && !is_positive(&sl) {
            Some("Enter TP or SL price")
        } else {
            None
        };
        (tp_error, sl_error, blocked)
    }

    fn can_submit(&self, cx: &App) -> bool {
        let busy = self
            .trading
            .read(cx)
            .busy_assets()
            .contains(&self.bound.position.market.asset_id().get());
        self.check(cx) == (None, None, None) && !busy
    }
}

impl Render for TpSlDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = &self.bound.position;
        let theme = cx.theme().clone();
        let (tp_error, sl_error, blocked) = self.check(cx);
        let can_submit = self.can_submit(cx);
        let mark = self.mark(cx).map_or(f64::NAN, |mark| number(&mark));
        let side = if p.is_long { "long" } else { "short" };
        let error = |id: &'static str, text: Option<&'static str>| {
            text.map(|text| {
                div()
                    .id(id)
                    .aria_label(text)
                    .test_support()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(text)
            })
        };
        v_flex()
            .id("tpsl-dialog")
            .aria_label(SharedString::from(format!(
                "Manage TP/SL for {} {side} position",
                p.coin
            )))
            .test_support()
            .gap_3()
            .children(stale_note("tpsl-stale", self.bound.stale.as_ref(), cx))
            .child(
                v_flex()
                    .gap_1()
                    .child(info_row("Size", format!("{} {}", p.size, p.coin), None, cx))
                    .child(info_row("Entry Price", p.price_text(p.entry_px), None, cx))
                    .child(info_row(
                        "Mark Price",
                        p.price_text(mark),
                        Some(theme.warning),
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("TP Price"),
                            )
                            .child(Input::new(&self.tp).id("tpsl-tp-price").small())
                            .children(error("tpsl-tp-error", tp_error)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("SL Price"),
                            )
                            .child(Input::new(&self.sl).id("tpsl-sl-price").small())
                            .children(error("tpsl-sl-error", sl_error)),
                    ),
            )
            .children(blocked.map(|text| {
                div()
                    .id("tpsl-blocked")
                    .aria_label(text)
                    .test_support()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(text)
            }))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("tpsl-cancel")
                            .ghost()
                            .small()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("tpsl-submit")
                            .primary()
                            .small()
                            .label("Confirm")
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.can_submit(cx) {
                                    return;
                                }
                                let Some(position) = this.bound.confirm(cx) else {
                                    cx.notify();
                                    return;
                                };
                                // The checks ran against the position on screen; a re-read one
                                // must pass them too.
                                if !this.can_submit(cx) {
                                    return;
                                }
                                let tp = this.tp.read(cx).value().to_string();
                                let sl = this.sl.read(cx).value().to_string();
                                let stamp = this.trading.read(cx).stamp(cx);
                                let Some(submission) = tpsl_submission(&position, &tp, &sl, &stamp)
                                else {
                                    return;
                                };
                                let submission = submission.held(this.bound.held());
                                window.close_dialog(cx);
                                this.trading
                                    .update(cx, |trading, cx| trading.submit(submission, cx));
                            })),
                    ),
            )
    }
}
