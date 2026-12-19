//! The order entry dock panel: the web's `TradePanel` (`components/trade/tradebox/*`). The form
//! is [`Form`], every number on screen comes from [`derive`], and the button submits through
//! [`Trading`].

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::account::{AccountState, QuoteCheck, truncate_decimals};
use ht_core::big::js_number_to_fixed;
use ht_core::display::{Locale, NumInput, NumberOpts, PriceOpts, TokenOpts};
use ht_core::market::Market;
use ht_core::order_format::Side;
use ht_core::order_plan::{OrderType, PlanId, SizeMode};
use ht_core::signing::{Address, L1Action, Tif, UpdateLeverageAction};
use ht_hl::ws::user::UserData;

use super::ticket::{
    self, ButtonAction, ButtonVariant, Connection, Form, Inputs, MarginMode, SIZE_PERCENTS, Ticket,
    accept_number, is_number_text,
};
use super::{OrderLabel, QueueOrderType, Reading, Submission, Trading, TradingEvent};
use crate::account::{Account, AccountState as AccountConnection, open_connect_dialog};
use crate::book::OrderEntryDraft;
use crate::feeds::{Live, Stream};
use crate::markets::Markets;
use crate::settings::Preferences;
use crate::store::SelectedMarket;
use crate::user::AccountData;
use crate::user::feeds::{HlUserFeeds, UserFeeds};
use crate::{icons, theme};

const LOCALE: Locale = Locale::EnUs;
/// Prices take any decimals on the web; the order rules round them. A cap keeps pasted noise out.
const PRICE_INPUT_DECIMALS: usize = 12;
const WEB_APP: &str = "https://app.hypeterminal.com";
/// Hyperliquid's slippage tolerance for a triggered TP/SL market order.
const MARKET_TRIGGER_SLIPPAGE_PERCENT: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Limit,
    Trigger,
    Size,
    ScaleStart,
    ScaleEnd,
    ScaleLevels,
    TwapHours,
    TwapMinutes,
    Tp,
    Sl,
    Leverage,
}

impl Field {
    const ALL: [Field; 11] = [
        Field::Limit,
        Field::Trigger,
        Field::Size,
        Field::ScaleStart,
        Field::ScaleEnd,
        Field::ScaleLevels,
        Field::TwapHours,
        Field::TwapMinutes,
        Field::Tp,
        Field::Sl,
        Field::Leverage,
    ];

    fn id(self) -> &'static str {
        match self {
            Field::Limit => "order-limit-price",
            Field::Trigger => "order-trigger-price",
            Field::Size => "order-size",
            Field::ScaleStart => "order-scale-start",
            Field::ScaleEnd => "order-scale-end",
            Field::ScaleLevels => "order-scale-levels",
            Field::TwapHours => "order-twap-hours",
            Field::TwapMinutes => "order-twap-minutes",
            Field::Tp => "order-tp-price",
            Field::Sl => "order-sl-price",
            Field::Leverage => "leverage-input",
        }
    }

    fn placeholder(self) -> &'static str {
        match self {
            Field::ScaleLevels => "4",
            Field::TwapHours | Field::TwapMinutes => "0",
            Field::Leverage => "10",
            _ => "0.00",
        }
    }

    /// Whole numbers only.
    fn integer(self) -> bool {
        matches!(
            self,
            Field::ScaleLevels | Field::TwapHours | Field::TwapMinutes | Field::Leverage
        )
    }
}

/// A submitted ticket: its reply clears the ticket only while the ticket still shows it, on the
/// same market and unchanged. The web clears whatever the ticket holds when any reply lands.
#[derive(Debug, Clone, PartialEq)]
struct SentDraft {
    plan: PlanId,
    market: String,
    form: Form,
}

/// The open leverage editor, bound to the account and perp it opened for. It closes when either
/// changes, and Apply signs for that perp only. The web's modal stays open across a market change
/// and applies to whichever market is selected when Apply is pressed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LeverageEdit {
    mode: MarginMode,
    account: Address,
    asset: u64,
    /// The leverage shown when it opened: what Apply sends when the field holds no number.
    leverage: u32,
    max_leverage: u32,
    is_only_isolated: bool,
}

/// A numeric input: the web's `NumberInput` refuses anything but digits and one point, so no
/// sign or exponent ever reaches the number code.
struct NumberField {
    state: Entity<InputState>,
    max_decimals: Rc<Cell<usize>>,
}

pub struct OrderEntryPanel {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    account: Entity<Account>,
    data: Entity<AccountData>,
    summary: Entity<crate::positions::AccountSummary>,
    trading: Entity<Trading>,
    feeds: Option<Rc<dyn UserFeeds>>,
    form: Form,
    fields: Vec<(Field, NumberField)>,
    /// `activeAssetData` for the connected account on the selected perp.
    quote: QuoteCheck,
    quote_key: Option<(String, String)>,
    quote_stale: bool,
    _quote: Option<Live>,
    /// The margin and leverage editor (the web's `MarginModeModal`), open or not.
    leverage_open: Option<LeverageEdit>,
    /// The last submission, as the ticket stood when it was sent.
    sent: Option<SentDraft>,
    /// The size slider, 0-100% of the max size. While dragged it shows the drag, not the size.
    slider: Entity<SliderState>,
    dragging: bool,
    focus: FocusHandle,
    preferences: Entity<Preferences>,
    _observers: Vec<Subscription>,
}

impl OrderEntryPanel {
    /// On the app's websocket, when the app has one.
    pub fn for_app(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        data: Entity<AccountData>,
        trading: Entity<Trading>,
        draft: Entity<OrderEntryDraft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let feeds = HlUserFeeds::from_app(cx).map(|feeds| Rc::new(feeds) as Rc<dyn UserFeeds>);
        Self::new(markets, selected, data, trading, draft, feeds, window, cx)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "every input is a distinct app entity"
    )]
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        data: Entity<AccountData>,
        trading: Entity<Trading>,
        draft: Entity<OrderEntryDraft>,
        feeds: Option<Rc<dyn UserFeeds>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let account = trading.read(cx).account().clone();
        // Market orders and closes take their slippage from settings, as the web's do.
        let preferences = Preferences::for_app(cx);
        let fields: Vec<(Field, NumberField)> = Field::ALL
            .iter()
            .map(|field| {
                let max_decimals = Rc::new(Cell::new(if field.integer() {
                    0
                } else {
                    PRICE_INPUT_DECIMALS
                }));
                let max = max_decimals.clone();
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(field.placeholder())
                        .validate(move |text, _| {
                            is_number_text(text) && accept_number("", text, max.get()) == text
                        })
                });
                (
                    *field,
                    NumberField {
                        state,
                        max_decimals,
                    },
                )
            })
            .collect();
        let slider = cx.new(|_| SliderState::new().min(0.0).max(100.0).step(0.1));
        let mut observers = vec![
            // `onValueChange` drags, `onValueCommitted` applies the percent.
            cx.subscribe_in(&slider, window, |this, _, event, window, cx| match event {
                SliderEvent::Change(_) => this.dragging = true,
                SliderEvent::Release(value) => {
                    this.dragging = false;
                    this.apply_percent(f64::from(value.end()), window, cx);
                }
            }),
            cx.observe(&markets, |this, _, cx| this.follow(cx)),
            cx.observe_in(&selected, window, |this, _, window, cx| {
                this.form.clear_market_values();
                this.dragging = false;
                this.follow(cx);
                this.sync_all(window, cx);
            }),
            cx.observe(&data, |this, _, cx| this.follow(cx)),
            cx.observe(&account, |this, _, cx| this.follow(cx)),
            cx.observe(&trading, |_, _, cx| cx.notify()),
            cx.observe(&preferences, |_, _, cx| cx.notify()),
            cx.subscribe_in(&trading, window, |this, _, event, window, cx| {
                let TradingEvent::TicketSettled { plan, clear } = event;
                this.settled(*plan, *clear, window, cx);
            }),
            cx.observe_in(&draft, window, |this, draft, window, cx| {
                let market = this.selected.read(cx).name().clone();
                if let Some(price) = draft.update(cx, |draft, _| draft.take(&market)) {
                    this.form.take_book_price(price);
                    this.sync_input(Field::Limit, window, cx);
                    cx.notify();
                }
            }),
        ];
        for (field, number) in &fields {
            let field = *field;
            observers.push(cx.subscribe_in(
                &number.state,
                window,
                move |this, state, event: &InputEvent, window, cx| {
                    if let InputEvent::Change = event {
                        let text = state.read(cx).value().to_string();
                        this.typed(field, &text, window, cx);
                    }
                },
            ));
        }
        let mut panel = Self {
            summary: crate::positions::summary(&data, &markets, &selected, cx),
            markets,
            selected,
            account,
            data,
            trading,
            feeds,
            form: Form::default(),
            fields,
            quote: QuoteCheck::Waiting,
            quote_key: None,
            quote_stale: false,
            _quote: None,
            leverage_open: None,
            sent: None,
            slider,
            dragging: false,
            focus: cx.focus_handle(),
            preferences,
            _observers: observers,
        };
        panel.sync_all(window, cx);
        panel.follow(cx);
        panel
    }

    /// A field's text by its element id.
    #[cfg(test)]
    pub fn field_text(&self, id: &str, cx: &App) -> String {
        Field::ALL
            .iter()
            .find(|field| field.id() == id)
            .map(|field| self.input(*field).state.read(cx).value().to_string())
            .unwrap_or_else(|| panic!("no field {id}"))
    }

    fn input(&self, field: Field) -> &NumberField {
        &self
            .fields
            .iter()
            .find(|(f, _)| *f == field)
            .expect("every field has an input")
            .1
    }

    fn market<'a>(&self, cx: &'a App) -> Option<&'a Market> {
        let name = self.selected.read(cx).name().clone();
        self.markets.read(cx).market(&name)
    }

    fn mark_px(&self, cx: &App) -> Option<String> {
        let name = self.selected.read(cx).name().clone();
        self.markets
            .read(cx)
            .ctx(&name)
            .and_then(|ctx| ctx.mark_px.clone())
    }

    /// The book mid (`allMids`), when there is one.
    fn mid_px(&self, cx: &App) -> Option<f64> {
        let name = self.selected.read(cx).name().clone();
        self.markets
            .read(cx)
            .ctx(&name)
            .and_then(|ctx| ctx.mid_px.as_deref())
            .map(ht_core::account::to_number_or_zero)
            .filter(|mid| *mid > 0.0)
    }

    fn connection(&self, cx: &App) -> Connection {
        match self.account.read(cx).state() {
            AccountConnection::Connected(_) => Connection::Connected,
            AccountConnection::Checking => Connection::Checking,
            AccountConnection::Disconnected | AccountConnection::Failed(_) => {
                Connection::Disconnected
            }
        }
    }

    /// Follows the connected account and selected perp with one `activeAssetData` feed.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let user = self
            .data
            .read(cx)
            .connected_address()
            .map(|a| a.to_string());
        let coin = self
            .market(cx)
            .and_then(Market::perp)
            .map(|perp| perp.name.clone());
        // `useEffect`: spot has no trigger orders.
        if self.market(cx).is_some_and(|m| m.perp().is_none()) && self.form.order_type.is_trigger()
        {
            self.form.set_order_type(OrderType::Market);
        }
        let asset = self
            .market(cx)
            .and_then(Market::perp)
            .map(|perp| perp.asset_id.get());
        let account = self.data.read(cx).connected_address();
        if self
            .leverage_open
            .is_some_and(|edit| Some(edit.account) != account || Some(edit.asset) != asset)
        {
            self.leverage_open = None;
        }
        let key = user.zip(coin);
        if key != self.quote_key {
            self.quote_key = key.clone();
            self.quote = QuoteCheck::Waiting;
            self.quote_stale = false;
            self._quote = match (key, self.feeds.clone()) {
                (Some((user, coin)), Some(feeds)) => {
                    let stream: Stream<UserData> = feeds.active_asset_data(&user, &coin);
                    Some(Live::spawn(
                        stream,
                        cx,
                        Self::apply_quote,
                        Self::set_quote_stale,
                    ))
                }
                _ => None,
            };
        }
        cx.notify();
    }

    fn apply_quote(&mut self, batch: Vec<UserData>) {
        if let Some(UserData::ActiveAssetData(data)) = batch.into_iter().last() {
            self.quote = QuoteCheck::Live(*data);
        }
    }

    fn set_quote_stale(&mut self, stale: bool) {
        self.quote_stale = stale;
    }

    /// `QuoteCheck` as `computeQuote` reads it: a stale feed is waiting.
    fn quote(&self) -> QuoteCheck {
        if self.quote_stale {
            QuoteCheck::Waiting
        } else {
            self.quote.clone()
        }
    }

    pub fn ticket(&self, cx: &App) -> Ticket {
        let market = self.market(cx);
        let mark_px = self.mark_px(cx);
        let data = self.data.read(cx);
        let account = if data.connected_address().is_some() {
            data.account_state()
        } else {
            AccountState::Loading
        };
        let quote = self.quote();
        let position_szi = market.and_then(|market| {
            data.positions()?
                .into_iter()
                .find(|p| p.coin == market.name())
                .map(|p| p.szi.clone())
        });
        ticket::derive(
            &self.form,
            &Inputs {
                market,
                mark_px: mark_px.as_deref(),
                connection: self.connection(cx),
                account: &account,
                quote: &quote,
                position_szi: position_szi.as_deref(),
                submitting: self.trading.read(cx).is_submitting(),
            },
        )
    }

    /// A field's text changed: accept it the way the web's `NumberInput` does.
    fn typed(&mut self, field: Field, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ticket = self.ticket(cx);
        let max = match field {
            Field::Size => ticket.size_input_decimals as usize,
            f if f.integer() => 0,
            _ => PRICE_INPUT_DECIMALS,
        };
        let previous = self.text(field, &ticket);
        let accepted = accept_number(&previous, text, max);
        let market = self.market(cx).cloned();
        match field {
            Field::Limit => self.form.limit_price = accepted.clone(),
            Field::Trigger => self.form.trigger_price = accepted.clone(),
            Field::Size => ticket::set_size(&mut self.form, market.as_ref(), accepted.clone()),
            Field::ScaleStart => self.form.scale_start = accepted.clone(),
            Field::ScaleEnd => self.form.scale_end = accepted.clone(),
            Field::ScaleLevels => self.form.scale_levels = ticket::scale_levels(&accepted),
            Field::TwapHours | Field::TwapMinutes => {
                let (hours, minutes) = ticket::twap_hours_minutes(self.form.twap_minutes);
                let (hours, minutes) = match field {
                    Field::TwapHours => (accepted.clone(), minutes.to_string()),
                    _ => (hours.to_string(), accepted.clone()),
                };
                self.form.twap_minutes = ticket::twap_total(&hours, &minutes);
            }
            Field::Tp => self.form.tp_price = accepted.clone(),
            Field::Sl => self.form.sl_price = accepted.clone(),
            Field::Leverage => {}
        }
        if matches!(field, Field::TwapHours | Field::TwapMinutes) {
            // `TradeFormTwap`'s fields read the stored total back, so a value out of range shows
            // as the one that will be signed (90 minutes reads 59).
            self.sync_input(Field::TwapHours, window, cx);
            self.sync_input(Field::TwapMinutes, window, cx);
        } else if accepted != text {
            self.set_input(field, &accepted, window, cx);
        }
        cx.notify();
    }

    /// What a field shows for the form as it stands.
    fn text(&self, field: Field, ticket: &Ticket) -> String {
        let (hours, minutes) = ticket::twap_hours_minutes(self.form.twap_minutes);
        match field {
            Field::Limit => self.form.limit_price.clone(),
            Field::Trigger => self.form.trigger_price.clone(),
            Field::Size => ticket.size_input.clone(),
            Field::ScaleStart => self.form.scale_start.clone(),
            Field::ScaleEnd => self.form.scale_end.clone(),
            Field::ScaleLevels => ht_core::big::js_number_string(self.form.scale_levels),
            Field::TwapHours => {
                if hours > 0 {
                    hours.to_string()
                } else {
                    String::new()
                }
            }
            Field::TwapMinutes => {
                if minutes > 0 {
                    minutes.to_string()
                } else {
                    String::new()
                }
            }
            Field::Tp => self.form.tp_price.clone(),
            Field::Sl => self.form.sl_price.clone(),
            // Not part of the form: read where it is applied.
            Field::Leverage => String::new(),
        }
    }

    fn set_input(&self, field: Field, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.input(field).state.clone();
        let text = text.to_owned();
        state.update(cx, |input, cx| {
            if input.value() != text.as_str() {
                input.set_value(text, window, cx);
            }
        });
    }

    fn sync_input(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let ticket = self.ticket(cx);
        let text = self.text(field, &ticket);
        self.input(Field::Size)
            .max_decimals
            .set(ticket.size_input_decimals as usize);
        self.set_input(field, &text, window, cx);
    }

    fn sync_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for field in Field::ALL {
            if field != Field::Leverage {
                self.sync_input(field, window, cx);
            }
        }
    }

    /// `shouldClearTicket`, for the ticket the reply belongs to only.
    fn settled(&mut self, plan: PlanId, clear: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sent) = self.sent.take_if(|sent| sent.plan == plan) else {
            return;
        };
        let market = self.selected.read(cx).name().to_string();
        if clear && sent.market == market && sent.form == self.form {
            self.reset_form(window, cx);
        }
    }

    fn reset_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.reset();
        self.sync_all(window, cx);
        cx.notify();
    }

    fn set_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.form.side = side;
        self.sync_input(Field::Size, window, cx);
        cx.notify();
    }

    fn set_order_type(&mut self, order_type: OrderType, cx: &mut Context<Self>) {
        self.form.set_order_type(order_type);
        cx.notify();
    }

    fn toggle_size_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ticket = self.ticket(cx);
        let market = self.market(cx).cloned();
        ticket::toggle_size_mode(&mut self.form, market.as_ref(), &ticket);
        self.sync_input(Field::Size, window, cx);
        cx.notify();
    }

    fn apply_percent(&mut self, pct: f64, window: &mut Window, cx: &mut Context<Self>) {
        let ticket = self.ticket(cx);
        if let Some(size) = ticket::size_for_percent_of(&self.form, &ticket, pct) {
            let market = self.market(cx).cloned();
            ticket::set_size(&mut self.form, market.as_ref(), size);
            self.sync_input(Field::Size, window, cx);
        }
        cx.notify();
    }

    /// Puts the book mid in a price field. The web labels this "Mid" but inserts the mark, which
    /// can sit past the ask or bid.
    fn mid(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let ticket = self.ticket(cx);
        let Some(mid) = self.mid_px(cx) else {
            return;
        };
        let text = js_number_to_fixed(mid, ticket.price_decimals);
        match field {
            Field::Trigger => self.form.trigger_price = text,
            _ => self.form.limit_price = text,
        }
        self.sync_input(field, window, cx);
        cx.notify();
    }

    /// The button: connect, deposit on the web, or send the order.
    pub fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ticket = self.ticket(cx);
        if ticket.button.disabled {
            return;
        }
        match ticket.button.action {
            ButtonAction::Connect => open_connect_dialog(self.account.clone(), window, cx),
            ButtonAction::Deposit => cx.open_url(WEB_APP),
            ButtonAction::Nothing => {}
            ButtonAction::Submit => self.submit(&ticket, cx),
        }
    }

    fn submit(&mut self, ticket: &Ticket, cx: &mut Context<Self>) {
        let Some(market) = self.market(cx).cloned() else {
            return;
        };
        let mark_px = self.mark_px(cx).unwrap_or_default();
        let stamp = self.trading.read(cx).stamp(cx);
        self.sent = Some(SentDraft {
            plan: stamp.plan_id,
            market: self.selected.read(cx).name().to_string(),
            form: self.form.clone(),
        });
        let built = ticket::submission(
            &self.form,
            ticket,
            &market,
            &mark_px,
            self.preferences.read(cx).settings().slippage_bps(),
            &stamp,
        );
        let form = &self.form;
        self.trading.update(cx, |trading, cx| match built {
            Ok(submission) => trading.submit(submission, cx),
            Err(error) => trading.report_not_sent(
                stamp.plan_id,
                OrderLabel {
                    market: ticket.base_token.clone(),
                    is_buy: form.side == Side::Buy,
                    size: truncate_decimals(&ticket.order_size, ticket.sz_decimals),
                    price: None,
                    order_type: QueueOrderType::Market,
                    tp_price: None,
                    sl_price: None,
                },
                error.to_string(),
                cx,
            ),
        });
    }

    fn open_leverage(&mut self, ticket: &Ticket, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.data.read(cx).connected_address();
        let asset = self
            .market(cx)
            .and_then(Market::perp)
            .map(|perp| perp.asset_id.get());
        let (Some(account), Some(asset)) = (account, asset) else {
            return;
        };
        self.leverage_open = Some(LeverageEdit {
            mode: ticket.margin_mode,
            account,
            asset,
            leverage: ticket.leverage,
            max_leverage: ticket.capabilities.max_leverage,
            is_only_isolated: ticket.capabilities.is_only_isolated,
        });
        self.set_input(Field::Leverage, &ticket.leverage.to_string(), window, cx);
        cx.notify();
    }

    fn set_margin_mode(&mut self, mode: MarginMode, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.leverage_open {
            edit.mode = mode;
        }
        cx.notify();
    }

    /// `applyMarginAndLeverage`: `updateLeverage` with the chosen mode and the leverage clamped to
    /// 1..=max.
    fn apply_leverage(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.leverage_open.take() else {
            return;
        };
        if self.data.read(cx).connected_address() != Some(edit.account) {
            cx.notify();
            return;
        }
        let typed = self
            .input(Field::Leverage)
            .state
            .read(cx)
            .value()
            .to_string();
        let leverage = typed
            .parse::<f64>()
            .map_or(f64::from(edit.leverage), f64::round)
            .clamp(1.0, f64::from(edit.max_leverage.max(1)));
        let is_cross = edit.mode == MarginMode::Cross && !edit.is_only_isolated;
        let asset = edit.asset;
        let action = L1Action::UpdateLeverage(UpdateLeverageAction {
            asset,
            is_cross,
            leverage: leverage as u32,
        });
        self.trading.update(cx, |trading, cx| {
            trading.submit(
                Submission {
                    action,
                    reading: Reading::Leverage { asset },
                },
                cx,
            );
        });
        cx.notify();
    }
}

fn usd(value: f64) -> String {
    ht_core::display::format_usd(LOCALE, NumInput::Num(value), NumberOpts::default())
}

fn price_text(value: f64, decimals: u32) -> String {
    ht_core::display::format_price(
        LOCALE,
        NumInput::Num(value),
        PriceOpts {
            number: NumberOpts::decimals(decimals.min(100) as u8),
            trim_zeros: None,
        },
    )
}

fn token_text(value: f64, decimals: u32, symbol: &str) -> String {
    ht_core::display::format_token(
        LOCALE,
        NumInput::Num(value),
        TokenOpts {
            number: NumberOpts::decimals(decimals.min(100) as u8),
            symbol: Some(symbol),
        },
    )
}

/// `convertFeeToPercentageString`: tenths of a basis point as a percent.
fn builder_fee_text(fee: u32) -> String {
    format!(
        "{}%",
        ht_core::big::js_number_string(f64::from(fee) / 1000.0)
    )
}

impl OrderEntryPanel {
    fn label(&self, text: impl Into<SharedString>, cx: &App) -> Div {
        div()
            .text_size(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(text.into().to_uppercase())
    }

    fn number_input(&self, field: Field, disabled: bool) -> Input {
        Input::new(&self.input(field).state)
            .id(field.id())
            .small()
            .text_xs()
            .bg(transparent_black())
            .min_h(px(28.))
            .when(disabled, |input| input.opacity(0.55))
            .disabled(disabled)
    }

    fn price_row(
        &self,
        title: &'static str,
        field: Field,
        ticket: &Ticket,
        cx: &mut Context<Self>,
    ) -> Div {
        let mid_id: SharedString = format!("{}-mid", field.id()).into();
        let theme = cx.theme();
        let mid = self
            .mid_px(cx)
            .map(|value| js_number_to_fixed(value, ticket.price_decimals));
        v_flex()
            .gap_1()
            .pt_2p5()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .justify_between()
                    .child(self.label(title, cx))
                    .children(mid.clone().map(|price| {
                        div()
                            .text_size(px(10.))
                            .text_color(theme.muted_foreground)
                            .child(price)
                    })),
            )
            .child(
                self.number_input(field, ticket.form_disabled)
                    .when_some(mid, |input, price| {
                        input.suffix(
                            Button::new(mid_id)
                                .ghost()
                                .xsmall()
                                .px_1()
                                .accessibility_label(format!("Mid {price}"))
                                .tooltip("Use the current mid price")
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(theme.primary)
                                        .child(icons::crosshair(12., theme.primary))
                                        .child("Mid"),
                                )
                                .disabled(ticket.form_disabled)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.mid(field, window, cx)
                                })),
                        )
                    }),
            )
    }

    fn header(&self, ticket: &Ticket, cx: &mut Context<Self>) -> Div {
        let current = self.form.order_type;
        let is_spot = ticket.is_spot;
        let panel = cx.weak_entity();
        let margin = match ticket.margin_mode {
            MarginMode::Cross => "Cross",
            MarginMode::Isolated => "Isolated",
        };
        let leverage_label: SharedString = format!("{margin} · {}x", ticket.leverage).into();
        let title = order_type_label(current);
        let order_type = Button::new("order-type")
            .ghost()
            .xsmall()
            .px_1p5()
            .accessibility_label(title)
            .tooltip("Order type")
            .child(
                h_flex()
                    .gap_0p5()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .child(icons::caret_down(11., cx.theme().muted_foreground)),
            )
            .dropdown_menu(move |menu, _, _| {
                ORDER_TYPES
                    .iter()
                    .copied()
                    .filter(|ty| !is_spot || !ty.is_trigger())
                    .fold(
                        menu.min_w(px(160.)).accessibility_label("Order type"),
                        |menu, ty| {
                            let weak = panel.clone();
                            let label = order_type_label(ty);
                            let id: SharedString =
                                format!("order-type-{}", order_type_id(ty)).into();
                            menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div()
                                        .id(id.clone())
                                        .aria_label(label)
                                        .test_support()
                                        .text_xs()
                                        .child(label)
                                })
                                .accessibility_label(label)
                                .checked(current == ty)
                                .on_click(move |_, _, cx| {
                                    weak.update(cx, |this, cx| {
                                        if !ty.is_trigger()
                                            || this.market(cx).and_then(Market::perp).is_some()
                                        {
                                            this.set_order_type(ty, cx)
                                        }
                                    })
                                    .ok();
                                }),
                            )
                        },
                    )
            });
        let theme = cx.theme();
        v_flex()
            .gap_4()
            .child(h_flex().justify_between().child(order_type).when(
                ticket.capabilities.is_leveraged,
                |header| {
                    let connected = self.data.read(cx).connected_address().is_some();
                    header.child(
                        Button::new("leverage-button")
                            .ghost()
                            .xsmall()
                            .px_0()
                            .accessibility_label(leverage_label.clone())
                            .tooltip(if connected {
                                "Edit margin and leverage"
                            } else {
                                "Connect your wallet to change leverage"
                            })
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(theme.muted_foreground)
                                    .child(leverage_label)
                                    .child(icons::pencil_simple(12., theme.muted_foreground)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.data.read(cx).connected_address().is_some() {
                                    this.open_leverage(&this.ticket(cx), window, cx)
                                } else {
                                    open_connect_dialog(this.account.clone(), window, cx)
                                }
                            })),
                    )
                },
            ))
            .child(
                h_flex()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted)
                    .child(self.side_button(Side::Buy, ticket, cx))
                    .child(self.side_button(Side::Sell, ticket, cx)),
            )
    }

    fn side_button(&self, side: Side, ticket: &Ticket, cx: &mut Context<Self>) -> Button {
        let theme = cx.theme();
        let (id, label, color) = match side {
            Side::Buy => ("side-buy", ticket.side_labels.0, theme.success),
            Side::Sell => ("side-sell", ticket.side_labels.1, theme.danger),
        };
        let active = self.form.side == side;
        Button::new(id)
            .ghost()
            .h(px(38.))
            .p_0()
            .flex_1()
            .aria_selected(active)
            .accessibility_label(label)
            .child(
                h_flex()
                    .size_full()
                    .justify_center()
                    .rounded(theme.radius)
                    .when(active, |segment| {
                        segment
                            .border_1()
                            .border_color(color.opacity(0.85))
                            .bg(color.opacity(0.09))
                    })
                    .text_sm()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(if active {
                        color
                    } else {
                        theme.muted_foreground
                    })
                    .child(label),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.set_side(side, window, cx)))
    }

    fn leverage_editor(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let edit = self.leverage_open?;
        let mode = edit.mode;
        let theme = cx.theme().clone();
        let busy = self.trading.read(cx).is_updating_leverage(edit.asset);
        Some(
            v_flex()
                .id("leverage-editor")
                .test_support()
                .gap_2()
                .p_2()
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border)
                .child(self.label("Margin mode", cx))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("margin-cross")
                                .xsmall()
                                .outline()
                                .selected(mode == MarginMode::Cross)
                                .disabled(edit.is_only_isolated)
                                .label("Cross")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_margin_mode(MarginMode::Cross, cx)
                                })),
                        )
                        .child(
                            Button::new("margin-isolated")
                                .xsmall()
                                .outline()
                                .selected(mode == MarginMode::Isolated)
                                .label("Isolated")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_margin_mode(MarginMode::Isolated, cx)
                                })),
                        ),
                )
                .child(self.label(format!("Leverage (1-{}x)", edit.max_leverage), cx))
                .child(self.number_input(Field::Leverage, false))
                .child(
                    h_flex()
                        .gap_1()
                        .justify_end()
                        .child(
                            Button::new("leverage-cancel")
                                .xsmall()
                                .ghost()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.leverage_open = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("leverage-apply")
                                .xsmall()
                                .primary()
                                .loading(busy)
                                .label("Apply")
                                .on_click(cx.listener(|this, _, _, cx| this.apply_leverage(cx))),
                        ),
                ),
        )
    }

    fn balance_rows(&self, ticket: &Ticket, cx: &mut Context<Self>) -> Div {
        let connected = self.connection(cx) == Connection::Connected;
        let ready = matches!(
            ticket.collateral,
            ht_core::account::Collateral::Ready { .. }
        );
        let available = if connected && ready {
            let decimals = if ticket.is_spot && self.form.side == Side::Sell {
                ticket.sz_decimals
            } else {
                2
            };
            token_text(ticket.available_balance, decimals, &ticket.available_token)
        } else {
            ht_core::display::FALLBACK.to_owned()
        };
        v_flex()
            .pt_3()
            .gap_1()
            .text_size(px(10.))
            .child(
                h_flex()
                    .justify_between()
                    .child(self.label("AVAILABLE", cx))
                    .child(
                        div()
                            .id("order-available")
                            .aria_label(SharedString::from(available.clone()))
                            .test_support()
                            .child(available),
                    ),
            )
            .when(!ticket.is_spot && ticket.position_size != 0.0, |rows| {
                let sign = if ticket.position_size > 0.0 { "+" } else { "" };
                let text = format!(
                    "{sign}{} {}",
                    truncate_decimals(
                        &ht_core::big::js_number_string(ticket.position_size),
                        ticket.sz_decimals
                    ),
                    ticket.base_token
                );
                let color = if ticket.position_size > 0.0 {
                    theme::tokens(cx).market_up.hsla()
                } else {
                    theme::tokens(cx).market_down.hsla()
                };
                rows.child(
                    h_flex()
                        .justify_between()
                        .child(self.label("POSITION", cx))
                        .child(
                            div()
                                .id("order-position")
                                .aria_label(SharedString::from(text.clone()))
                                .test_support()
                                .text_color(color)
                                .child(text),
                        ),
                )
            })
    }

    fn size_block(&self, ticket: &Ticket, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let conversion = (ticket.size_value > 0.0).then(|| match self.form.size_mode {
            SizeMode::Base => format!("≈ {} USD", js_number_to_fixed(ticket.order_value, 2)),
            SizeMode::Quote => format!(
                "≈ {} {}",
                truncate_decimals(&ticket.order_size, ticket.sz_decimals),
                ticket.base_token
            ),
        });
        let disabled = ticket.form_disabled || ticket.max_size <= 0.0;
        v_flex()
            .gap_1()
            .pt_3()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .justify_between()
                    .child(self.label("Size", cx))
                    .children(conversion.map(|text| {
                        div()
                            .id("order-size-conversion")
                            .aria_label(SharedString::from(text.clone()))
                            .test_support()
                            .text_size(px(10.))
                            .text_color(theme.muted_foreground)
                            .child(text)
                    })),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .child(self.number_input(Field::Size, ticket.form_disabled)),
                    )
                    .child(
                        Button::new("order-size-unit")
                            .ghost()
                            .xsmall()
                            .min_w(px(64.))
                            .h(px(28.))
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .child(ticket.size_mode_label.clone())
                                    .child(icons::caret_down(12., theme.muted_foreground)),
                            )
                            .accessibility_label(ticket.size_mode_label.clone())
                            .tooltip("Switch between base and quote size")
                            .disabled(ticket.form_disabled)
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.toggle_size_mode(window, cx)
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .id("order-size-slider")
                    .aria_label(SharedString::from(format!(
                        "{}%",
                        js_number_to_fixed(ticket.slider_value(), 1)
                    )))
                    .test_support()
                    .pt_1p5()
                    .when(disabled, |slider| slider.opacity(0.45))
                    .child(
                        Slider::new(&self.slider)
                            .horizontal()
                            .disabled(disabled)
                            .accessibility_label("Size percent"),
                    ),
            )
            .child(
                h_flex()
                    .justify_between()
                    .children(SIZE_PERCENTS.iter().map(|pct| {
                        let pct = *pct;
                        let id: SharedString = format!("order-size-pct-{pct}").into();
                        Button::new(id)
                            .xsmall()
                            .ghost()
                            .px_0()
                            .h(px(16.))
                            .accessibility_label(format!("{pct}%"))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme.muted_foreground)
                                    .font_weight(FontWeight::NORMAL)
                                    .child(format!("{pct}%")),
                            )
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_percent(f64::from(pct), window, cx)
                            }))
                    })),
            )
    }

    fn tif_menu(&self, disabled: bool, cx: &Context<Self>) -> Div {
        const CHOICES: [(Tif, &str, &str); 3] = [
            (Tif::Gtc, "order-tif-gtc", "GTC"),
            (Tif::Ioc, "order-tif-ioc", "IOC"),
            (Tif::Alo, "order-tif-alo", "Post Only"),
        ];
        let theme = cx.theme();
        let current = self.form.tif;
        let title = CHOICES
            .iter()
            .find(|(tif, _, _)| *tif == current)
            .map_or("–", |x| x.2);
        let panel = cx.weak_entity();
        let limit = self.form.order_type == OrderType::Limit;
        h_flex()
            .ml_auto()
            .gap_1p5()
            .child(self.label("TIF", cx))
            .child(
                Button::new("order-tif")
                    .ghost()
                    .xsmall()
                    .px_1p5()
                    .h(px(26.))
                    .border_1()
                    .border_color(theme.border)
                    .accessibility_label(title)
                    .tooltip("Time in force")
                    .disabled(disabled)
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .child(title)
                            .child(icons::caret_down(11., theme.muted_foreground)),
                    )
                    .dropdown_menu(move |menu, _, _| {
                        CHOICES
                            .into_iter()
                            .filter(|(tif, _, _)| limit || *tif != Tif::Ioc)
                            .fold(
                                menu.min_w(px(124.)).accessibility_label("Time in force"),
                                |menu, (tif, id, label)| {
                                    let panel = panel.clone();
                                    menu.item(
                                        PopupMenuItem::element(move |_, _| {
                                            div()
                                                .id(id)
                                                .aria_label(label)
                                                .test_support()
                                                .text_xs()
                                                .child(label)
                                        })
                                        .accessibility_label(label)
                                        .checked(current == tif)
                                        .on_click(
                                            move |_, _, cx| {
                                                panel
                                                    .update(cx, |this, cx| {
                                                        if this.form.order_type == OrderType::Limit
                                                            || (this.form.order_type
                                                                == OrderType::Scale
                                                                && tif != Tif::Ioc)
                                                        {
                                                            this.form.tif = tif;
                                                            cx.notify();
                                                        }
                                                    })
                                                    .ok();
                                            },
                                        ),
                                    )
                                },
                            )
                    }),
            )
    }

    fn options(&self, ticket: &Ticket, cx: &mut Context<Self>) -> Option<Div> {
        let order_type = self.form.order_type;
        let show_tif = matches!(order_type, OrderType::Limit | OrderType::Scale);
        if !ticket.capabilities.has_reduce_only && !ticket.can_use_tp_sl && !show_tif {
            return None;
        }
        let trigger = order_type.is_trigger();
        let disabled = ticket.form_disabled;
        Some(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2p5()
                        .text_xs()
                        .when(ticket.capabilities.has_reduce_only, |row| {
                            row.child(
                                Checkbox::new("order-reduce-only")
                                    .accessibility_label("Reduce Only")
                                    .child(div().text_xs().child("Reduce Only"))
                                    .when(disabled, |control| control.opacity(0.58))
                                    .checked(trigger || self.form.reduce_only)
                                    .disabled(disabled || trigger)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.form.reduce_only = *checked;
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(ticket.can_use_tp_sl, |row| {
                            row.child(
                                Checkbox::new("order-tpsl")
                                    .accessibility_label("TP/SL")
                                    .child(div().text_xs().child("TP/SL"))
                                    .when(disabled, |control| control.opacity(0.58))
                                    .checked(self.form.tp_sl_enabled)
                                    .disabled(disabled)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.form.tp_sl_enabled = *checked;
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(show_tif, |row| row.child(self.tif_menu(disabled, cx))),
                )
                .when(ticket.can_use_tp_sl && self.form.tp_sl_enabled, |block| {
                    block.child(
                        h_flex()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(self.label("TP Price", cx))
                                    .child(self.number_input(Field::Tp, disabled)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(self.label("SL Price", cx))
                                    .child(self.number_input(Field::Sl, disabled)),
                            ),
                    )
                }),
        )
    }

    fn scale_block(&self, ticket: &Ticket, cx: &mut Context<Self>) -> Div {
        let disabled = ticket.form_disabled;
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(self.label("Start", cx))
                            .child(self.number_input(Field::ScaleStart, disabled)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(self.label("End", cx))
                            .child(self.number_input(Field::ScaleEnd, disabled)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(self.label("Orders", cx))
                    .child(self.number_input(Field::ScaleLevels, disabled)),
            )
    }

    fn twap_block(&self, ticket: &Ticket, cx: &mut Context<Self>) -> Div {
        let disabled = ticket.form_disabled;
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(self.label("Hours", cx))
                            .child(self.number_input(Field::TwapHours, disabled)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(self.label("Minutes", cx))
                            .child(self.number_input(Field::TwapMinutes, disabled)),
                    ),
            )
            .child(
                Checkbox::new("order-twap-randomize")
                    .label("Randomize")
                    .checked(self.form.twap_randomize)
                    .disabled(disabled)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.form.twap_randomize = *checked;
                        cx.notify();
                    })),
            )
    }

    fn summary(&self, ticket: &Ticket, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let leveraged = !ticket.is_spot;
        let mut items: Vec<(&'static str, String, Option<Hsla>)> = Vec::new();
        if leveraged {
            let liq = ticket.liq_price.filter(|p| *p != 0.0).map_or_else(
                || ht_core::display::FALLBACK.to_owned(),
                |p| price_text(p, ticket.price_decimals),
            );
            items.push((
                "Liq. Price",
                liq,
                ticket.liq_warning.then_some(theme.danger),
            ));
        }
        items.push(("Order Value", usd(ticket.order_value), None));
        if leveraged {
            items.push(("Margin Req.", usd(ticket.margin_required), None));
        }
        if self.form.order_type.is_market_execution() {
            // A market stop or take profit is signed as a trigger with `isMarket`: when it fires,
            // Hyperliquid fills it within its own tolerance, and the setting never reaches it.
            // The web shows the setting here.
            let slippage = if self.form.order_type.is_trigger() {
                format!("{MARKET_TRIGGER_SLIPPAGE_PERCENT}% (set by Hyperliquid)")
            } else {
                ticket::slippage_percent_text(
                    self.preferences.read(cx).settings().slippage_percent(),
                )
            };
            items.push(("Slippage", slippage, None));
        }
        items.push((
            "Est. Fee",
            if ticket.order_value > 0.0 {
                format!(
                    "{} ({})",
                    ticket.fee_rate_percent,
                    usd(ticket.estimated_fee)
                )
            } else {
                ticket.fee_rate_percent.clone()
            },
            None,
        ));
        // Shown only when orders carry it: an account that never approved the builder trades
        // without one.
        if let Some(builder) = self.trading.read(cx).builder(cx) {
            items.push(("Builder Fee", builder_fee_text(builder.fee), None));
        }
        v_flex()
            .id("order-summary")
            .test_support()
            .pt_4()
            .gap_2()
            .text_xs()
            .children(items.into_iter().map(|(title, value, color)| {
                let id: SharedString = format!(
                    "order-summary-{}",
                    title
                        .to_lowercase()
                        .replace([' ', '.'], "-")
                        .trim_end_matches('-')
                )
                .into();
                let editable = title == "Slippage" && !self.form.order_type.is_trigger();
                h_flex()
                    .min_h(px(20.))
                    .gap_2()
                    .justify_between()
                    .text_color(theme.muted_foreground)
                    .child(title)
                    .child(
                        h_flex()
                            .id(id)
                            .gap_1()
                            .aria_label(SharedString::from(value.clone()))
                            .test_support()
                            .when_some(color, |div, color| div.text_color(color))
                            .child(value)
                            .when(editable, |row| {
                                row.cursor_pointer()
                                    .text_color(theme.foreground)
                                    .hover(|s| s.text_color(theme.primary))
                                    .on_click(|_, window, cx| crate::settings::open(window, cx))
                                    .child(icons::pencil_simple(11., theme.muted_foreground))
                            }),
                    )
            }))
    }
}

const ORDER_TYPES: [OrderType; 8] = [
    OrderType::Market,
    OrderType::Limit,
    OrderType::StopMarket,
    OrderType::StopLimit,
    OrderType::TakeProfitMarket,
    OrderType::TakeProfitLimit,
    OrderType::Twap,
    OrderType::Scale,
];

fn order_type_label(order_type: OrderType) -> &'static str {
    match order_type {
        OrderType::Market => "Market",
        OrderType::Limit => "Limit",
        OrderType::StopMarket => "Stop Market",
        OrderType::StopLimit => "Stop Limit",
        OrderType::TakeProfitMarket => "TP Market",
        OrderType::TakeProfitLimit => "TP Limit",
        OrderType::Twap => "TWAP",
        OrderType::Scale => "Scale",
    }
}

fn order_type_id(order_type: OrderType) -> &'static str {
    match order_type {
        OrderType::Market => "market",
        OrderType::Limit => "limit",
        OrderType::StopMarket => "stop-market",
        OrderType::StopLimit => "stop-limit",
        OrderType::TakeProfitMarket => "tp-market",
        OrderType::TakeProfitLimit => "tp-limit",
        OrderType::Twap => "twap",
        OrderType::Scale => "scale",
    }
}

impl Render for OrderEntryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().height < px(720.);
        let ticket = self.ticket(cx);
        let theme = cx.theme().clone();
        let order_type = self.form.order_type;
        self.input(Field::Size)
            .max_decimals
            .set(ticket.size_input_decimals as usize);
        let percent = ticket.slider_value() as f32;
        if !self.dragging && self.slider.read(cx).value().end() != percent {
            self.slider
                .update(cx, |slider, cx| slider.set_value(percent, window, cx));
        }
        let errors =
            (ticket.show_validation_errors && !ticket.validation.errors.is_empty()).then(|| {
                ticket
                    .validation
                    .errors
                    .iter()
                    .map(|error| error.message.clone())
                    .collect::<Vec<_>>()
                    .join(" • ")
            });
        let button = &ticket.button;
        let submitting = self.trading.read(cx).is_submitting();
        let submit = Button::new("order-submit")
            .h(px(36.))
            .w_full()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(button.text.clone()),
            )
            .accessibility_label(button.text.clone())
            .disabled(button.disabled)
            .loading(submitting);
        let submit = match button.variant {
            ButtonVariant::Buy => submit.success(),
            ButtonVariant::Sell => submit.danger(),
            ButtonVariant::Neutral => submit.primary(),
        };
        v_flex()
            .id("order-entry")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .bg(theme::surface(cx))
            .text_color(theme.foreground)
            .child(
                v_flex()
                    .size_full()
                    .child(
                        v_flex()
                            .flex_none()
                            .w_full()
                            .p_3()
                            .gap(px(if compact { 8. } else { 12. }))
                            .child(self.header(&ticket, cx))
                            .children(self.leverage_editor(cx))
                            .child(self.balance_rows(&ticket, cx))
                            .when(order_type.uses_trigger_price(), |panel| {
                                panel.child(self.price_row(
                                    "Trigger Price",
                                    Field::Trigger,
                                    &ticket,
                                    cx,
                                ))
                            })
                            .when(order_type.uses_limit_price(), |panel| {
                                panel.child(self.price_row(
                                    "Limit Price",
                                    Field::Limit,
                                    &ticket,
                                    cx,
                                ))
                            })
                            .child(self.size_block(&ticket, cx))
                            .when(order_type.is_scale(), |panel| {
                                panel.child(self.scale_block(&ticket, cx))
                            })
                            .when(order_type.is_twap(), |panel| {
                                panel.child(self.twap_block(&ticket, cx))
                            })
                            .children(self.options(&ticket, cx))
                            .child(
                                v_flex()
                                    .pt(px(if compact { 8. } else { 30. }))
                                    .gap_2()
                                    .children(errors.map(|text| {
                                        div()
                                            .id("order-errors")
                                            .aria_label(SharedString::from(text.clone()))
                                            .test_support()
                                            .text_xs()
                                            .text_color(theme.danger)
                                            .child(text)
                                    }))
                                    .child(submit.on_click(
                                        cx.listener(|this, _, window, cx| this.press(window, cx)),
                                    )),
                            )
                            .child(self.summary(&ticket, cx)),
                    )
                    .child(div().flex_1())
                    .child(self.summary.clone())
                    .overflow_y_scrollbar(),
            )
    }
}

impl BasePanel for OrderEntryPanel {
    fn panel_name(&self) -> &'static str {
        "order-entry"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for OrderEntryPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Order entry"
    }
}

impl EventEmitter<PanelEvent> for OrderEntryPanel {}

impl Focusable for OrderEntryPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
