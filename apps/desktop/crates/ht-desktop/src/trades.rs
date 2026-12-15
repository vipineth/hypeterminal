//! The trades tape. Port of `apps/terminal/src/components/trade/orderbook/trades-panel.tsx`, with
//! the web's trades ring buffer (`packages/hl-react/src/registries/subscription.ts`).

use std::rc::Rc;

use chrono::{Local, TimeZone as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::book::{ProcessedTrade, RawTrade, TradeSide, process_trade, trade_row_text};
use ht_core::display::Locale;

use crate::book::unit_token;
use crate::feeds::{Feeds, Live};
use crate::markets::Markets;
use crate::settings::Preferences;
use crate::store::SelectedMarket;
use crate::theme;

/// The web keeps the newest 100 trades per coin.
pub const TAPE_CAPACITY: usize = 100;

/// Minutes east of UTC on this machine at `epoch_ms`, for the tape's local times.
fn local_offset_minutes(epoch_ms: i64) -> i32 {
    Local
        .timestamp_millis_opt(epoch_ms)
        .single()
        .map_or(0, |time| time.offset().local_minus_utc() / 60)
}

/// The newest trades first, unique by `hash:tid`, at most [`TAPE_CAPACITY`].
#[derive(Debug, Default)]
pub struct Tape {
    trades: Vec<(i64, ProcessedTrade)>,
}

impl Tape {
    /// `RingBuffer.add`: new keys append, then a stable sort by time, newest first, then the cap.
    pub fn add(&mut self, trades: impl IntoIterator<Item = RawTrade>) {
        for trade in trades {
            let offset = local_offset_minutes(trade.time);
            let processed = process_trade(Locale::EnUs, &trade, offset);
            if self.trades.iter().all(|(_, held)| held.id != processed.id) {
                self.trades.push((trade.time, processed));
            }
        }
        self.trades
            .sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        self.trades.truncate(TAPE_CAPACITY);
    }

    pub fn iter(&self) -> impl Iterator<Item = &ProcessedTrade> {
        self.trades.iter().map(|(_, trade)| trade)
    }
}

pub struct TradesPanel {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    preferences: Entity<Preferences>,
    feeds: Option<Rc<dyn Feeds>>,
    coin: Option<String>,
    live: Option<Live>,
    tape: Tape,
    stale: bool,
    focus: FocusHandle,
    _observers: Vec<Subscription>,
}

impl TradesPanel {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        preferences: Entity<Preferences>,
        feeds: Option<Rc<dyn Feeds>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observers = vec![
            cx.observe(&markets, |this, _, cx| this.resubscribe(cx)),
            cx.observe(&selected, |this, _, cx| this.resubscribe(cx)),
            cx.observe(&preferences, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            markets,
            selected,
            preferences,
            feeds,
            coin: None,
            live: None,
            tape: Tape::default(),
            stale: false,
            focus: cx.focus_handle(),
            _observers: observers,
        };
        this.resubscribe(cx);
        this
    }

    fn resubscribe(&mut self, cx: &mut Context<Self>) {
        let name = self.selected.read(cx).name();
        let wanted = self.markets.read(cx).market(name).map(|_| name.to_string());
        if wanted == self.coin {
            return;
        }
        self.live = None;
        self.tape = Tape::default();
        self.stale = false;
        if let (Some(coin), Some(feeds)) = (&wanted, &self.feeds) {
            self.live = Some(Live::spawn(
                feeds.trades(coin),
                cx,
                |this: &mut Self, batches| this.tape.add(batches.into_iter().flatten()),
                |this: &mut Self, stale| this.stale = stale,
            ));
        }
        self.coin = wanted;
        cx.notify();
    }
}

impl Render for TradesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tokens = theme::tokens(cx);
        let quote = self.preferences.read(cx).settings().orderbook_in_quote();
        let market = self.markets.read(cx).market(self.selected.read(cx).name());
        let decimals = |value: u32| u8::try_from(value).unwrap_or(u8::MAX);
        let price_decimals = market.map_or(2, |market| decimals(market.price_decimals()));
        let sz_decimals = market.map_or(4, |market| decimals(market.sz_decimals()));
        let size_label = SharedString::from(format!("SIZE ({})", unit_token(market, quote)));
        let rows: Vec<_> = self
            .tape
            .iter()
            .enumerate()
            .map(|(index, trade)| {
                let text = trade_row_text(Locale::EnUs, trade, price_decimals, sz_decimals, quote);
                let color = match trade.side {
                    TradeSide::Buy => tokens.market_up.hsla(),
                    TradeSide::Sell => tokens.market_down.hsla(),
                };
                let label =
                    SharedString::from(format!("{} {} {}", trade.time, text.price, text.size));
                h_flex()
                    .id(("trade-row", index))
                    .aria_label(label)
                    .test_support()
                    .flex_none()
                    .py_0p5()
                    .gap_2()
                    .text_xs()
                    .hover(|row| row.bg(theme.accent))
                    .child(div().flex_1().child(trade.time.clone()))
                    .child(
                        div()
                            .flex_1()
                            .text_right()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color)
                            .child(text.price),
                    )
                    .child(div().flex_1().text_right().child(text.size))
            })
            .collect();
        let status = rows.is_empty().then_some("Waiting for trades...");
        v_flex()
            .id("trades")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .id("trades-header")
                    .flex_none()
                    .px_2()
                    .py_1p5()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().flex_1().child("TIME"))
                    .child(div().flex_1().text_right().child("PRICE"))
                    .child(
                        div()
                            .id("trades-size-unit")
                            .flex_1()
                            .text_right()
                            .cursor_pointer()
                            .hover(|cell| cell.text_color(theme.foreground))
                            .aria_label(size_label.clone())
                            .test_support()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preferences.update(cx, |preferences, cx| {
                                    preferences.toggle_orderbook_in_quote(cx)
                                });
                            }))
                            .child(size_label),
                    ),
            )
            .when(self.stale, |panel| {
                panel.child(
                    div()
                        .id("trades-stale")
                        .aria_label("Reconnecting")
                        .test_support()
                        .flex_none()
                        .px_2()
                        .text_xs()
                        .text_color(theme.warning)
                        .child("Reconnecting"),
                )
            })
            .children(status.map(|status| {
                div()
                    .id("trades-status")
                    .aria_label(status)
                    .test_support()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .child(status)
            }))
            .child(
                v_flex()
                    .id("trades-list")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .py_1()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}

impl BasePanel for TradesPanel {
    fn panel_name(&self) -> &'static str {
        "trades"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TradesPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("tab-trades").test_support().child("Trades")
    }
}

impl EventEmitter<PanelEvent> for TradesPanel {}

impl Focusable for TradesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Local, TimeZone as _};
    use ht_core::book::{TradeSide, process_trade};
    use ht_core::display::Locale;

    use super::{TAPE_CAPACITY, Tape, local_offset_minutes};
    use crate::book::tests::trade;

    #[test]
    fn the_tape_is_newest_first_unique_and_capped() {
        let mut tape = Tape::default();
        tape.add((0..80).map(|i| trade(i, 1_000 + i as i64, "B")));
        tape.add((40..150).map(|i| trade(i, 1_000 + i as i64, "A")));
        let ids: Vec<_> = tape.iter().map(|trade| trade.id.clone()).collect();
        assert_eq!(ids.len(), TAPE_CAPACITY);
        assert_eq!(ids[0], "0x95:149", "newest first");
        assert_eq!(ids[99], "0x32:50", "oldest kept");
        let side_of = |tid: u64| {
            tape.iter()
                .find(|trade| trade.id.ends_with(&format!(":{tid}")))
                .map(|trade| trade.side)
        };
        assert_eq!(
            side_of(60),
            Some(TradeSide::Buy),
            "a replayed trade keeps its first copy"
        );
    }

    #[test]
    fn times_are_local() {
        let time = 1_700_000_000_000;
        let offset = local_offset_minutes(time);
        let shown = process_trade(Locale::EnUs, &trade(1, time, "B"), offset).time;
        let expected = Local
            .timestamp_millis_opt(time)
            .unwrap()
            .format("%I:%M:%S %p")
            .to_string();
        assert_eq!(shown, expected);
    }
}
