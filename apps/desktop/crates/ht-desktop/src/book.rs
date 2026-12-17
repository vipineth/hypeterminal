//! The order book panel. Port of `apps/terminal/src/components/trade/orderbook/orderbook-panel.tsx`
//! and `orderbook-row.tsx`; the math and strings come from `ht_core::book`.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::book::{
    BookLevel, MAX_ROWS_PER_SIDE, MIN_ROWS_PER_SIDE, PriceGrouping, ROW_HEIGHT_PX, RawBook,
    book_row_text, max_total, price_grouping_options, process_levels, spread_text,
};
use ht_core::display::{self, Locale, NumberOpts};
use ht_core::market::{Market, MarketKind};

use crate::feeds::{BookParams, Feeds, HlFeeds, Live};
use crate::markets::{Markets, pair_name};
use crate::settings::Preferences;
use crate::store::SelectedMarket;
use crate::trades::TradesPanel;
use crate::{icons, theme};

const LOCALE: Locale = Locale::EnUs;
const ROW_HEIGHT: Pixels = px(ROW_HEIGHT_PX);
const SPREAD_HEIGHT: Pixels = px(29.);
/// `nSigFigs` the web subscribes with before price groupings exist.
const DEFAULT_SIG_FIGS: u8 = 5;

/// The usual two-place spread hides entire ticks in small spot markets.
/// Keep the percentage convention and show the server's sub-cent precision.
fn spread_label(spread: Option<&str>, mark: Option<&str>) -> String {
    let Some(amount) = spread.and_then(|s| s.parse::<f64>().ok()) else {
        return spread_text(LOCALE, spread, mark);
    };
    if amount == 0. || amount.abs() >= 0.01 {
        return spread_text(LOCALE, spread, mark);
    }
    let precise = NumberOpts {
        min_fraction_digits: Some(2),
        max_fraction_digits: Some(12),
        ..Default::default()
    };
    let percent = display::get_percent(spread.into(), mark.into());
    format!(
        "{} ({}%)",
        display::format_number(LOCALE, spread.into(), precise),
        display::format_number(LOCALE, percent.into(), NumberOpts::decimals(3)),
    )
}

/// `getBaseQuoteFromPairName`: `BTC` or `USDC` from `BTC-USDC`, `PURR` or `USDC` from `PURR/USDC`.
pub fn unit_token(market: Option<&Market>, quote: bool) -> SharedString {
    let Some(market) = market else {
        return SharedString::default();
    };
    let separator = if market.kind() == MarketKind::Spot {
        '/'
    } else {
        '-'
    };
    let mut parts = pair_name(market).splitn(2, separator);
    let base = parts.next().unwrap_or_default();
    let token = if quote {
        parts.next().unwrap_or_default()
    } else {
        base
    };
    token.to_owned().into()
}

/// What the order form starts from. Clicking a book row sets the price, like the web's
/// `useOrderbookActions().setSelectedPrice`; the order entry module reads it.
#[derive(Debug, Default)]
pub struct OrderEntryDraft {
    price: Option<(SharedString, f64)>,
}

impl OrderEntryDraft {
    #[cfg(test)]
    pub fn price(&self) -> Option<f64> {
        self.price.as_ref().map(|(_, price)| *price)
    }

    /// The order ticket takes the clicked price once, like `clearSelectedPrice`.
    pub fn take(&mut self, market: &str) -> Option<f64> {
        let (source, price) = self.price.take()?;
        (market == source.as_str()).then_some(price)
    }

    pub fn set_price(&mut self, market: SharedString, price: f64, cx: &mut Context<Self>) {
        self.price = Some((market, price));
        cx.notify();
    }
}

/// The book and trades panels for the dock, on the app's websocket.
pub fn panels(
    markets: &Entity<Markets>,
    selected: &Entity<SelectedMarket>,
    draft: &Entity<OrderEntryDraft>,
    cx: &mut App,
) -> (Entity<OrderBookPanel>, Entity<TradesPanel>) {
    let feeds = HlFeeds::from_app(cx).map(|feeds| Rc::new(feeds) as Rc<dyn Feeds>);
    panels_on(feeds, markets, selected, draft, cx)
}

fn panels_on(
    feeds: Option<Rc<dyn Feeds>>,
    markets: &Entity<Markets>,
    selected: &Entity<SelectedMarket>,
    draft: &Entity<OrderEntryDraft>,
    cx: &mut App,
) -> (Entity<OrderBookPanel>, Entity<TradesPanel>) {
    // Sizes in the base token or the quote (`price × size`), for the book and the tape both.
    let preferences = Preferences::for_app(cx);
    let book = cx.new(|cx| {
        OrderBookPanel::new(
            markets.clone(),
            selected.clone(),
            preferences.clone(),
            draft.clone(),
            feeds.clone(),
            cx,
        )
    });
    let trades =
        cx.new(|cx| TradesPanel::new(markets.clone(), selected.clone(), preferences, feeds, cx));
    (book, trades)
}

pub struct OrderBookPanel {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    preferences: Entity<Preferences>,
    draft: Entity<OrderEntryDraft>,
    feeds: Option<Rc<dyn Feeds>>,
    /// `getPriceGroupingKey` of the user's pick; it carries across markets, like the web's.
    grouping_key: Option<String>,
    params: Option<BookParams>,
    live: Option<Live>,
    book: Option<RawBook>,
    stale: bool,
    rows_per_side: usize,
    focus: FocusHandle,
    _observers: Vec<Subscription>,
}

impl OrderBookPanel {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        preferences: Entity<Preferences>,
        draft: Entity<OrderEntryDraft>,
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
            draft,
            feeds,
            grouping_key: None,
            params: None,
            live: None,
            book: None,
            stale: false,
            rows_per_side: MAX_ROWS_PER_SIDE,
            focus: cx.focus_handle(),
            _observers: observers,
        };
        this.resubscribe(cx);
        this
    }

    /// The groupings for the selected market's mark, and the one in use.
    fn groupings(&self, cx: &App) -> (Vec<PriceGrouping>, Option<PriceGrouping>) {
        let markets = self.markets.read(cx);
        let mark = markets
            .ctx(self.selected.read(cx).name())
            .and_then(|ctx| ctx.mark_px.as_deref()?.parse().ok());
        let options = price_grouping_options(mark);
        let current = options
            .iter()
            .find(|option| Some(&option.key) == self.grouping_key.as_ref())
            .or(options.first())
            .cloned();
        (options, current)
    }

    fn wanted(&self, cx: &App) -> Option<BookParams> {
        let name = self.selected.read(cx).name();
        self.markets.read(cx).market(name)?;
        let (_, grouping) = self.groupings(cx);
        Some(BookParams {
            coin: name.to_string(),
            n_sig_figs: grouping
                .as_ref()
                .map_or(DEFAULT_SIG_FIGS, |grouping| grouping.n_sig_figs),
            mantissa: grouping.and_then(|grouping| grouping.mantissa),
        })
    }

    /// Converges the live subscription on the market and grouping on screen.
    fn resubscribe(&mut self, cx: &mut Context<Self>) {
        let wanted = self.wanted(cx);
        if wanted == self.params {
            return;
        }
        self.live = None;
        self.book = None;
        self.stale = false;
        if let (Some(params), Some(feeds)) = (&wanted, &self.feeds) {
            let stream = feeds.l2_book(params);
            self.live = Some(Live::spawn(
                stream,
                cx,
                |this: &mut Self, mut books| this.book = books.pop(),
                |this: &mut Self, stale| this.stale = stale,
            ));
        }
        self.params = wanted;
        cx.notify();
    }

    fn pick_grouping(&mut self, key: String, cx: &mut Context<Self>) {
        self.grouping_key = Some(key);
        self.resubscribe(cx);
        cx.notify();
    }

    /// `useOrderbookRows`: as many rows per side as fit, 3 to 20.
    fn fit_rows(&mut self, height: Pixels, cx: &mut Context<Self>) {
        let per_side = ((height - SPREAD_HEIGHT) / 2.0 / ROW_HEIGHT)
            .floor()
            .max(0.0) as usize;
        let rows = per_side.clamp(MIN_ROWS_PER_SIDE, MAX_ROWS_PER_SIDE);
        if rows != self.rows_per_side {
            self.rows_per_side = rows;
            cx.notify();
        }
    }

    fn header(
        &self,
        options: Vec<PriceGrouping>,
        current: Option<&PriceGrouping>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let market = self.markets.read(cx).market(self.selected.read(cx).name());
        let token = unit_token(
            market,
            self.preferences.read(cx).settings().orderbook_in_quote(),
        );
        let grouping: SharedString =
            current.map_or("-".into(), |grouping| grouping.label.clone().into());
        let compact = token.chars().count() > 4 || grouping.len() > 5;
        let stacked = token.chars().count() > 6 || grouping.len() > 6;
        let size = px(if compact { 10. } else { 11. });
        let panel = cx.weak_entity();
        let tick = Button::new("book-grouping")
            .ghost()
            .xsmall()
            .when(stacked, |button| button.h(px(15.)))
            .px_0p5()
            .flex_none()
            .accessibility_label(grouping.clone())
            .tooltip("Price grouping")
            .disabled(options.is_empty())
            .child(
                h_flex()
                    .gap_0p5()
                    .text_color(theme.foreground)
                    .text_size(size)
                    .child(grouping.clone())
                    .child(icons::caret_down(11., theme.muted_foreground)),
            )
            .dropdown_menu(move |menu, _, _| {
                options.iter().enumerate().fold(
                    menu.min_w(px(108.)).accessibility_label("Price grouping"),
                    |menu, (index, option)| {
                        let active = grouping.as_str() == option.label;
                        let key = option.key.clone();
                        let label = SharedString::from(option.label.clone());
                        let text = label.clone();
                        let weak = panel.clone();
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div()
                                    .id(("book-grouping-option", index))
                                    .aria_label(text.clone())
                                    .test_support()
                                    .text_xs()
                                    .child(text.clone())
                            })
                            .accessibility_label(label)
                            .checked(active)
                            .on_click(move |_, _, cx| {
                                weak.update(cx, |this, cx| this.pick_grouping(key.clone(), cx))
                                    .ok();
                            }),
                        )
                    },
                )
            });
        let other = unit_token(
            market,
            !self.preferences.read(cx).settings().orderbook_in_quote(),
        );
        let toggle = |id: &'static str, heading: &'static str| {
            let label = SharedString::from(format!("{heading} ({token})"));
            let tip: SharedString = format!("{label} · Show size and total in {other}").into();
            div()
                .id(id)
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .flex_1()
                .min_w_0()
                .text_right()
                .truncate()
                .cursor_pointer()
                .hover(|cell| cell.text_color(theme.foreground))
                .aria_label(label.clone())
                .test_support()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.preferences.update(cx, |preferences, cx| {
                        preferences.toggle_orderbook_in_quote(cx)
                    });
                }))
                .when(!stacked, |cell| cell.child(label))
                .when(stacked, |cell| {
                    cell.flex()
                        .flex_col()
                        .line_height(px(13.))
                        .child(heading)
                        .child(div().truncate().child(token.clone()))
                })
        };
        h_flex()
            .id("book-header")
            .flex_none()
            .px_2()
            .h(px(33.))
            .gap_1()
            .text_size(size)
            .text_color(theme.muted_foreground)
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_0p5()
                    .flex_1()
                    .when(stacked, |cell| {
                        cell.flex_col().items_start().gap_0().line_height(px(13.))
                    })
                    .child("PRICE")
                    .child(tick),
            )
            .child(toggle("book-size-unit", "Size"))
            .child(toggle("book-total-unit", "Total"))
            .into_any_element()
    }

    fn row(
        &self,
        id: (&'static str, usize),
        level: &BookLevel,
        ask: bool,
        text: RowStyle,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        let row = book_row_text(
            LOCALE,
            level,
            text.max_total,
            text.price_decimals,
            text.sz_decimals,
        );
        let alpha = if theme.mode.is_dark() { 0.25 } else { 0.18 };
        let (price_color, bar) = if ask {
            let red = tokens.text_error.hsla();
            (
                tokens.market_down.hsla(),
                linear_gradient(
                    90.,
                    linear_color_stop(red.opacity(0.), 0.),
                    linear_color_stop(red.opacity(alpha), 1.),
                ),
            )
        } else {
            let green = tokens.text_success.hsla();
            (
                tokens.market_up.hsla(),
                linear_gradient(
                    90.,
                    linear_color_stop(green.opacity(alpha), 0.),
                    linear_color_stop(green.opacity(0.), 1.),
                ),
            )
        };
        let label = SharedString::from(format!("{} {} {}", row.price, row.size, row.total));
        let price = level.price;
        let source = self.selected.read(cx).name().clone();
        div()
            .id(id)
            .relative()
            .flex_none()
            .h(relative(1. / self.rows_per_side as f32))
            .max_h(px(22.))
            .when(!self.stale, |row| {
                row.cursor_pointer().hover(|row| row.bg(theme.accent))
            })
            .aria_label(label)
            .test_support()
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.stale && this.selected.read(cx).name() == &source {
                    this.draft
                        .update(cx, |draft, cx| draft.set_price(source.clone(), price, cx));
                }
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(ask, |bar| bar.right_0())
                    .when(!ask, |bar| bar.left_0())
                    .w(relative((row.depth_pct / 100.) as f32))
                    .bg(bar),
            )
            .child(
                h_flex()
                    .relative()
                    .size_full()
                    .px_2()
                    .gap_1()
                    .text_size(px(11.))
                    .whitespace_nowrap()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(price_color)
                            .child(row.price),
                    )
                    .child(div().flex_1().text_right().child(row.size))
                    .child(div().flex_1().text_right().child(row.total)),
            )
            .into_any_element()
    }
}

/// What every row of one render shares.
#[derive(Clone, Copy)]
struct RowStyle {
    max_total: f64,
    price_decimals: u8,
    sz_decimals: u8,
}

impl Render for OrderBookPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (options, current) = self.groupings(cx);
        let market = self
            .markets
            .read(cx)
            .market(self.selected.read(cx).name())
            .cloned();
        let mark = self
            .markets
            .read(cx)
            .ctx(self.selected.read(cx).name())
            .and_then(|ctx| ctx.mark_px.clone());
        let decimals = |value: u32| u8::try_from(value).unwrap_or(u8::MAX);
        let quote = self.preferences.read(cx).settings().orderbook_in_quote();
        let style = RowStyle {
            max_total: 0.,
            price_decimals: current.as_ref().map_or_else(
                || {
                    market
                        .as_ref()
                        .map_or(2, |market| decimals(market.price_decimals()))
                },
                |grouping| decimals(grouping.decimals),
            ),
            sz_decimals: if quote {
                2
            } else {
                market
                    .as_ref()
                    .map_or(4, |market| decimals(market.sz_decimals()))
            },
        };
        let limit = Some(self.rows_per_side);
        let (bids, asks) = self.book.as_ref().map_or_else(Default::default, |book| {
            (
                process_levels(&book.levels[0], limit, quote),
                process_levels(&book.levels[1], limit, quote),
            )
        });
        let style = RowStyle {
            max_total: max_total(&bids, &asks),
            ..style
        };
        let spread: SharedString = spread_label(
            self.book.as_ref().and_then(|book| book.spread.as_deref()),
            mark.as_deref(),
        )
        .into();
        let status = if asks.is_empty() {
            Some("Waiting for order book…")
        } else {
            None
        };
        let ask_rows: Vec<_> = asks
            .iter()
            .enumerate()
            .rev()
            .map(|(index, level)| self.row(("book-ask", index), level, true, style, cx))
            .collect();
        let bid_rows: Vec<_> = bids
            .iter()
            .enumerate()
            .map(|(index, level)| self.row(("book-bid", index), level, false, style, cx))
            .collect();
        let view = cx.entity();
        v_flex()
            .id("order-book")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .text_color(theme.foreground)
            .child(self.header(options, current.as_ref(), cx))
            .child(
                v_flex()
                    .id("book-body")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, _, cx| {
                                view.update(cx, |this, cx| this.fit_rows(bounds.size.height, cx))
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .justify_end()
                            .children(ask_rows)
                            .children(status.map(|status| {
                                div()
                                    .id("book-status")
                                    .aria_label(status)
                                    .test_support()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .child(status)
                            })),
                    )
                    .child(
                        h_flex()
                            .id("book-spread")
                            .aria_label(spread.clone())
                            .test_support()
                            .flex_none()
                            .h(SPREAD_HEIGHT)
                            .px_2()
                            .justify_between()
                            .text_xs()
                            .border_y_1()
                            .border_color(theme.border)
                            .when(!self.stale, |row| row.child("Spread"))
                            .when(self.stale, |row| {
                                row.child(
                                    div()
                                        .id("book-stale")
                                        .aria_label("Reconnecting")
                                        .test_support()
                                        .text_color(theme.warning)
                                        .child("Reconnecting"),
                                )
                            })
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.muted_foreground)
                                    .child(spread),
                            ),
                    )
                    .child(v_flex().flex_1().min_h_0().children(bid_rows)),
            )
    }
}

impl BasePanel for OrderBookPanel {
    fn panel_name(&self) -> &'static str {
        "order-book"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for OrderBookPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("tab-order-book")
            .test_support()
            .child("Order Book")
    }
}

impl EventEmitter<PanelEvent> for OrderBookPanel {}

impl Focusable for OrderBookPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::Duration;

    use gpui_kit::base::Root;
    use gpui_kit::component::h_flex;
    use gpui_kit::test::{TestAppContextExt as _, TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AnyWindowHandle, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, div, px, size,
    };
    use ht_core::book::{RawLevel, RawTrade};
    use tokio::sync::mpsc;

    // Not `super::*`: its `gpui_kit::*` would make `#[test]` inside `#[gpui_kit::test]` recurse.
    use super::{
        BookParams, Feeds, LOCALE, MAX_ROWS_PER_SIDE, MIN_ROWS_PER_SIDE, Markets, OrderBookPanel,
        OrderEntryDraft, RawBook, Rc, SelectedMarket, TradesPanel, book_row_text, max_total,
        panels_on, price_grouping_options, process_levels, theme,
    };
    use crate::feeds::fake::FakeFeeds;
    use crate::markets::MarketsUpdate;
    use crate::markets::tests::{ctx, fake_model};
    use crate::store::Store;

    const WAIT: Duration = Duration::from_secs(2);

    #[test]
    fn sub_cent_spreads_keep_their_significant_digits() {
        assert_eq!(
            super::spread_label(Some("0.00000001"), Some("0.0000018")),
            "0.00000001 (0.556%)"
        );
        assert_eq!(
            super::spread_label(Some("0.00250"), Some("0.5")),
            "0.0025 (0.500%)"
        );
        for value in [None, Some("0"), Some("1.00")] {
            assert_eq!(
                super::spread_label(value, Some("50000")),
                super::spread_text(LOCALE, value, Some("50000"))
            );
        }
    }

    /// Both panels side by side, as one window root.
    struct Panels {
        book: Entity<OrderBookPanel>,
        trades: Entity<TradesPanel>,
    }

    impl Render for Panels {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            h_flex()
                .size_full()
                .child(div().w(px(320.)).h_full().child(self.book.clone()))
                .child(div().w(px(320.)).h_full().child(self.trades.clone()))
        }
    }

    pub struct Harness {
        pub window: AnyWindowHandle,
        pub feeds: Rc<FakeFeeds>,
        pub book: Entity<OrderBookPanel>,
        pub selected: Entity<SelectedMarket>,
        pub draft: Entity<OrderEntryDraft>,
        _markets: mpsc::UnboundedSender<MarketsUpdate>,
    }

    pub fn open(cx: &mut TestAppContext, name: &str) -> Harness {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
        });
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(MarketsUpdate::Model(fake_model())).unwrap();
        tx.send(MarketsUpdate::Ctxs(vec![
            ("BTC".into(), ctx("100000", "95000", "900")),
            ("ETH".into(), ctx("3000", "3100", "500")),
        ]))
        .unwrap();
        let markets = cx.new(|cx| Markets::new(rx, cx));
        let dir =
            std::env::temp_dir().join(format!("ht-desktop-book-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let selected = cx.new(|_| SelectedMarket::new(Store::in_dir(&dir)));
        cx.run_until_parked();
        let feeds = Rc::new(FakeFeeds::default());
        let draft = cx.new(|_| OrderEntryDraft::default());
        let (book, trades) = cx.update(|cx| {
            let feeds = Some(feeds.clone() as Rc<dyn Feeds>);
            panels_on(feeds, &markets, &selected, &draft, cx)
        });
        let window = cx.open_window(size(px(640.), px(800.)), |window, cx| {
            let panels = cx.new(|_| Panels {
                book: book.clone(),
                trades,
            });
            Root::new(panels, window, cx)
        });
        Harness {
            window: window.into(),
            feeds,
            book,
            selected,
            draft,
            _markets: tx,
        }
    }

    fn level(px: u64, sz: &str) -> RawLevel {
        RawLevel {
            px: px.to_string(),
            sz: sz.into(),
            n: 1,
        }
    }

    /// `depth` levels a side around 100000, ten apart, sizes 0.5, 1.5, 2.5...
    pub fn fake_book(depth: u64) -> RawBook {
        let size = |i: u64| format!("{i}.5");
        RawBook {
            levels: [
                (0..depth)
                    .map(|i| level(99_990 - 10 * i, &size(i)))
                    .collect(),
                (0..depth)
                    .map(|i| level(100_010 + 10 * i, &size(i)))
                    .collect(),
            ],
            spread: Some("20".into()),
        }
    }

    pub fn trade(tid: u64, time: i64, side: &str) -> RawTrade {
        RawTrade {
            coin: "BTC".into(),
            side: side.into(),
            px: "100005.5".into(),
            sz: "0.25".into(),
            time,
            hash: format!("0x{tid:x}"),
            tid,
        }
    }

    fn rows(window: &Window, prefix: &str) -> Vec<String> {
        window
            .elements()
            .into_iter()
            .filter(|element| {
                element.path().last().is_some_and(|id| {
                    id.to_string()
                        .strip_prefix(prefix)
                        .is_some_and(|index| index.parse::<usize>().is_ok())
                })
            })
            .map(|element| element.label().unwrap().to_owned())
            .collect()
    }

    /// What `ht_core::book` says the rows read.
    fn expected(levels: &[RawLevel], other: &[RawLevel], rows: usize, quote: bool) -> Vec<String> {
        let side = process_levels(levels, Some(rows), quote);
        let max = max_total(&side, &process_levels(other, Some(rows), quote));
        side.iter()
            .map(|level| {
                let text = book_row_text(LOCALE, level, max, 0, if quote { 2 } else { 3 });
                format!("{} {} {}", text.price, text.size, text.total)
            })
            .collect()
    }

    fn last_book(h: &Harness) -> BookParams {
        h.feeds.books.borrow().last().unwrap().0.clone()
    }

    fn send_book(h: &Harness, cx: &mut TestAppContext, book: RawBook) {
        h.feeds
            .books
            .borrow()
            .last()
            .unwrap()
            .1
            .data
            .send(book)
            .unwrap();
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    async fn rows_render_from_the_book_like_ht_core(cx: &mut TestAppContext) {
        let h = open(cx, "rows");
        assert_eq!(
            last_book(&h),
            BookParams {
                coin: "BTC".into(),
                n_sig_figs: 5,
                mantissa: None
            }
        );
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("book-status").label(),
                Some("Waiting for order book…")
            );
        })
        .unwrap();

        let book = fake_book(40);
        send_book(&h, cx, book.clone());
        let fitted = h.book.read_with(cx, |book, _| book.rows_per_side);
        assert!(
            (MIN_ROWS_PER_SIDE..MAX_ROWS_PER_SIDE).contains(&fitted),
            "{fitted} rows fit in 800px"
        );
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            let [bids, asks] = &book.levels;
            let mut asks_top_down = expected(asks, bids, fitted, false);
            asks_top_down.reverse();
            assert_eq!(
                rows(window, "book-ask-"),
                asks_top_down,
                "best ask at the bottom"
            );
            assert_eq!(
                rows(window, "book-bid-"),
                expected(bids, asks, fitted, false)
            );
            assert_eq!(rows(window, "book-bid-")[0], "99,990 0.500 0.500");
            assert_eq!(window.find("book-spread").label(), Some("20.00 (0.020%)"));
            assert!(window.try_find("book-status").is_none());
        })
        .unwrap();

        let mut next = fake_book(40);
        next.levels[0][0].sz = "3.25".into();
        next.spread = Some("10".into());
        send_book(&h, cx, next);
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(rows(window, "book-bid-")[0], "99,990 3.250 3.250");
            assert_eq!(window.find("book-spread").label(), Some("10.00 (0.010%)"));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn rows_fit_the_panel_height(cx: &mut TestAppContext) {
        let h = open(cx, "fit");
        send_book(&h, cx, fake_book(40));
        cx.simulate_window_resize(h.window, size(px(640.), px(240.)));
        cx.update_window(h.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.wait_for(h.window, WAIT, |window, _| {
            rows(window, "book-ask-").len() < 6
        })
        .await;
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            let asks = rows(window, "book-ask-").len();
            assert!(asks >= MIN_ROWS_PER_SIDE, "{asks}");
            assert_eq!(asks, rows(window, "book-bid-").len());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn picking_a_grouping_resubscribes_with_its_sig_figs(cx: &mut TestAppContext) {
        let h = open(cx, "grouping");
        let options = price_grouping_options(Some(100_000.));
        for (index, n_sig_figs, mantissa) in [(3, 4, None), (1, 5, Some(2)), (5, 2, None)] {
            cx.update_window(h.window, |_, window, cx| {
                window.render_frame(cx);
                window.click("book-grouping", cx);
            })
            .unwrap();
            let option = ("book-grouping-option", index);
            cx.wait_for(h.window, WAIT, |window, _| {
                window.try_find(option).is_some()
            })
            .await;
            cx.update_window(h.window, |_, window, cx| window.click(option, cx))
                .unwrap();
            cx.run_until_parked();
            assert_eq!(
                last_book(&h),
                BookParams {
                    coin: "BTC".into(),
                    n_sig_figs,
                    mantissa
                }
            );
            cx.update_window(h.window, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(
                    window.find("book-grouping").label(),
                    Some(options[index].label.as_str())
                );
                assert!(window.try_find(option).is_none());
            })
            .unwrap();
        }
        let books = h.feeds.books.borrow();
        assert_eq!(books.len(), 4);
        assert!(books[..3].iter().all(|(_, sub)| sub.is_closed()));
        assert!(!books[3].1.is_closed());
    }

    #[gpui_kit::test]
    async fn quote_total_values_each_level_at_its_own_price(cx: &mut TestAppContext) {
        let h = open(cx, "quote-total");
        let mut book = fake_book(2);
        book.levels[0] = vec![level(100, "1"), level(90, "2")];
        send_book(&h, cx, book);
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("book-total-unit", cx);
            window.render_frame(cx);
            assert_eq!(rows(window, "book-bid-")[1], "90 180.00 280.00");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn the_size_unit_toggles_between_base_and_quote(cx: &mut TestAppContext) {
        let h = open(cx, "unit");
        let book = fake_book(5);
        send_book(&h, cx, book.clone());
        h.feeds.trades.borrow()[0]
            .1
            .data
            .send(vec![trade(1, 1_700_000_000_000, "B")])
            .unwrap();
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("book-size-unit").label(), Some("Size (BTC)"));
            assert_eq!(window.find("trades-size-unit").label(), Some("Size (BTC)"));
            assert!(rows(window, "trade-row-")[0].ends_with(" 100,005.500 0.250"));
            window.click("book-size-unit", cx);
        })
        .unwrap();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("book-size-unit").label(), Some("Size (USDC)"));
            assert_eq!(window.find("book-total-unit").label(), Some("Total (USDC)"));
            assert_eq!(window.find("trades-size-unit").label(), Some("Size (USDC)"));
            let [bids, asks] = &book.levels;
            assert_eq!(rows(window, "book-bid-"), expected(bids, asks, 20, true));
            assert_eq!(rows(window, "book-bid-")[0], "99,990 50.00K 50.00K");
            assert!(rows(window, "trade-row-")[0].ends_with(" 100,005.500 25,001.38"));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn changing_market_swaps_both_feeds(cx: &mut TestAppContext) {
        let h = open(cx, "market");
        send_book(&h, cx, fake_book(5));
        h.selected
            .update(cx, |selected, cx| selected.select("ETH", cx));
        cx.run_until_parked();

        let books = h.feeds.books.borrow();
        let trades = h.feeds.trades.borrow();
        assert_eq!(
            books
                .iter()
                .map(|(params, _)| params.coin.as_str())
                .collect::<Vec<_>>(),
            ["BTC", "ETH"]
        );
        assert_eq!(
            trades
                .iter()
                .map(|(coin, _)| coin.as_str())
                .collect::<Vec<_>>(),
            ["BTC", "ETH"]
        );
        assert!(
            books[0].1.is_closed() && trades[0].1.is_closed(),
            "BTC unsubscribed"
        );
        assert!(!books[1].1.is_closed() && !trades[1].1.is_closed());
        drop((books, trades));
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("book-status").is_some(), "old book cleared");
            assert_eq!(window.find("book-size-unit").label(), Some("Size (ETH)"));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn the_tape_keeps_the_newest_hundred(cx: &mut TestAppContext) {
        let h = open(cx, "tape");
        let feed = h.feeds.trades.borrow()[0].1.data.clone();
        let start = 1_700_000_000_000;
        feed.send((0..80).map(|i| trade(i, start + i as i64, "B")).collect())
            .unwrap();
        cx.run_until_parked();
        // A replay after a reconnect repeats 40 trades it already holds.
        feed.send((40..150).map(|i| trade(i, start + i as i64, "A")).collect())
            .unwrap();
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("trades-status").is_none());
            let trades = rows(window, "trade-row-");
            assert_eq!(trades.len(), 100);
            assert!(trades[0].ends_with(" 100,005.500 0.250"));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn clicking_a_row_picks_its_price(cx: &mut TestAppContext) {
        let h = open(cx, "pick");
        send_book(&h, cx, fake_book(5));
        let picked = |cx: &mut TestAppContext| h.draft.read_with(cx, |draft, _| draft.price());
        assert_eq!(picked(cx), None);
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(("book-bid", 0usize), cx);
        })
        .unwrap();
        assert_eq!(picked(cx), Some(99_990.0));
        cx.update_window(h.window, |_, window, cx| {
            window.click(("book-ask", 2usize), cx)
        })
        .unwrap();
        assert_eq!(picked(cx), Some(100_030.0));
    }

    #[gpui_kit::test]
    async fn a_stale_feed_shows_reconnecting(cx: &mut TestAppContext) {
        let h = open(cx, "stale");
        send_book(&h, cx, fake_book(5));
        h.feeds.books.borrow()[0].1.stale.send_replace(true);
        h.feeds.trades.borrow()[0].1.stale.send_replace(true);
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("book-stale").label(), Some("Reconnecting"));
            assert_eq!(window.find("trades-stale").label(), Some("Reconnecting"));
            window.click(("book-ask", 0usize), cx);
        })
        .unwrap();
        assert_eq!(h.draft.read_with(cx, |draft, _| draft.price()), None);
        h.feeds.books.borrow()[0].1.stale.send_replace(false);
        cx.run_until_parked();
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("book-stale").is_none());
        })
        .unwrap();
    }
}
