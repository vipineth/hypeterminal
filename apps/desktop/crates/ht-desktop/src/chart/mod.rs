//! The chart panel: the selected market's candles for one interval, live, with pan and zoom.

mod axis;
mod feed;
mod overlay;
mod plot;
mod series;
mod stats;
mod viewport;
mod volume;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use ht_core::market::Market;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use tokio::sync::mpsc::UnboundedSender;

use axis::{legend_price, legend_time, legend_volume};
pub use feed::CandleSource;
#[cfg(not(test))]
use feed::CandleUpdate;
/// For tests elsewhere that hand the chart fake candles.
#[cfg(test)]
pub use feed::{CandleStream, CandleUpdate};
use feed::{INTERVALS, Interval, default_interval};
use overlay::{LINE_TAG_HEIGHT, PriceLine, price_lines};
use plot::{ChartType, Colors, Layout, Scene};
use series::{Merge, Series};
use stats::FrameStats;
use viewport::Viewport;

use crate::markets::{FRAME, Markets};
use crate::store::SelectedMarket;
use crate::user::AccountData;
use crate::{icons, theme};

actions!(chart, [ZoomIn, ZoomOut, BackToLatest]);

const CONTEXT: &str = "Chart";
/// Keyboard zoom step.
const ZOOM_STEP: f32 = 1.25;
/// Scroll pixels for a factor of e in zoom.
const SCROLL_ZOOM: f32 = 200.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("+", ZoomIn, Some(CONTEXT)),
        KeyBinding::new("shift-=", ZoomIn, Some(CONTEXT)),
        KeyBinding::new("=", ZoomIn, Some(CONTEXT)),
        KeyBinding::new("-", ZoomOut, Some(CONTEXT)),
        KeyBinding::new("end", BackToLatest, Some(CONTEXT)),
    ]);
}

/// The web's `chartSymbolLabel`: a spot pair's own name, else the coin and its quote.
pub fn chart_label(market: &Market) -> String {
    match market {
        Market::Spot(spot) => spot.pair_name.clone(),
        Market::Perp(perp) | Market::BuilderPerp(perp) => {
            format!("{}-{}", perp.name, perp.quote.display_name)
        }
        Market::Outcome(outcome) => format!("{}-{}", outcome.name, outcome.quote.display_name),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Load {
    Loading,
    Ready,
    Failed(String),
}

/// Paging back through history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Older {
    Idle,
    Loading,
    /// The last page came back empty or failed.
    Exhausted,
}

/// The open stream for the market and interval on screen. Dropping it ends the feed.
struct Feed {
    coin: SharedString,
    older: UnboundedSender<u64>,
    _pump: Task<()>,
}

pub struct Chart {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    /// The account the bottom panels show, connected or watched; its lines are drawn.
    account: Entity<AccountData>,
    interval: &'static Interval,
    chart_type: ChartType,
    series: Series,
    load: Load,
    older: Older,
    viewport: Viewport,
    feed: Option<Feed>,
    /// Window position of the pointer while it is over the canvas.
    pointer: Option<Point<Pixels>>,
    /// The pointer's x at the last drag step while the left button is down on the canvas.
    drag_x: Option<Pixels>,
    /// The canvas bounds from the last prepaint; pointer math runs against them.
    canvas: Rc<Cell<Bounds<Pixels>>>,
    tz: TimeZone,
    stats: Option<FrameStats>,
    focus: FocusHandle,
    _observers: Vec<Subscription>,
}

impl Chart {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        account: Entity<AccountData>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observers = vec![
            cx.observe(&selected, |this, _, cx| this.open_feed(cx)),
            cx.observe(&markets, |_, _, cx| cx.notify()),
            cx.observe(&account, |_, _, cx| cx.notify()),
        ];
        let mut chart = Self {
            markets,
            selected,
            account,
            interval: default_interval(),
            chart_type: ChartType::default(),
            series: Series::default(),
            load: Load::Loading,
            older: Older::Idle,
            viewport: Viewport::default(),
            feed: None,
            pointer: None,
            drag_x: None,
            canvas: Rc::default(),
            tz: TimeZone::system(),
            stats: FrameStats::from_env(),
            focus: cx.focus_handle(),
            _observers: observers,
        };
        chart.open_feed(cx);
        chart
    }

    /// Opens the selected market's stream unless it is already open. The previous one is dropped.
    fn open_feed(&mut self, cx: &mut Context<Self>) {
        let coin = self.selected.read(cx).name().clone();
        if self.feed.as_ref().is_some_and(|feed| feed.coin == coin) {
            return;
        }
        self.reopen(coin, cx);
    }

    fn set_interval(&mut self, interval: &'static Interval, cx: &mut Context<Self>) {
        if self.interval == interval {
            return;
        }
        self.interval = interval;
        self.reload(cx);
    }

    fn set_chart_type(&mut self, chart_type: ChartType, cx: &mut Context<Self>) {
        self.chart_type = chart_type;
        cx.notify();
    }

    fn reopen(&mut self, coin: SharedString, cx: &mut Context<Self>) {
        self.feed = None;
        self.series = Series::default();
        self.load = Load::Loading;
        self.older = Older::Idle;
        self.viewport = Viewport::default();
        cx.notify();
        let Some(source) = cx.try_global::<CandleSource>().cloned() else {
            return;
        };
        let mut stream = source.open(&coin, self.interval);
        let pump = cx.spawn(async move |this, cx| {
            while let Some(first) = stream.updates.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = stream.updates.try_recv() {
                    batch.push(next);
                }
                if this
                    .update(cx, |chart, cx| {
                        let gap = batch.into_iter().any(|update| chart.apply(update));
                        if gap {
                            chart.reload(cx);
                            return;
                        }
                        chart.load_older_if_near_the_edge();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(FRAME).await;
            }
        });
        self.feed = Some(Feed {
            coin,
            older: stream.older,
            _pump: pump,
        });
    }

    /// Reloads history for the market and interval on screen.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let coin = self.selected.read(cx).name().clone();
        self.reopen(coin, cx);
    }

    /// Applies one update. True when a live candle skipped intervals (the socket was down, say)
    /// and history has to be reloaded to fill them.
    fn apply(&mut self, update: CandleUpdate) -> bool {
        match update {
            CandleUpdate::History(bars) => {
                self.series = Series::new(bars);
                self.load = Load::Ready;
            }
            CandleUpdate::Live(bar) => {
                let last = self.series.bars().last().map(|last| last.time);
                // Months run 28 to 31 days against a 30-day `ms`, so allow half an interval of slack.
                if last.is_some_and(|last| bar.time > last + self.interval.ms * 3 / 2) {
                    return true;
                }
                if self.load == Load::Ready && self.series.merge_live(bar) == Merge::Appended {
                    self.viewport.appended();
                }
            }
            CandleUpdate::Older(bars) => {
                self.older = if self.series.prepend(bars) == 0 {
                    Older::Exhausted
                } else {
                    Older::Idle
                };
            }
            CandleUpdate::Failed(error) => self.load = Load::Failed(error),
        }
        false
    }

    fn width(&self) -> f32 {
        (self.canvas.get().size.width.as_f32() - plot::price_axis_width(self.series.bars())).max(1.)
    }

    fn load_older_if_near_the_edge(&mut self) {
        let n = self.series.bars().len();
        if self.load != Load::Ready
            || self.older != Older::Idle
            || !self.viewport.wants_older(n, self.width())
        {
            return;
        }
        if let (Some(feed), Some(first)) = (&self.feed, self.series.bars().first()) {
            feed.older.send(first.time).ok();
            self.older = Older::Loading;
        }
    }

    fn change_view(
        &mut self,
        change: impl FnOnce(&mut Viewport, usize, f32),
        cx: &mut Context<Self>,
    ) {
        let (n, width) = (self.series.bars().len(), self.width());
        change(&mut self.viewport, n, width);
        self.load_older_if_near_the_edge();
        cx.notify();
    }

    fn zoom_by_key(&mut self, factor: f32, cx: &mut Context<Self>) {
        self.change_view(
            |view, n, width| view.zoom(factor, view.zoom_anchor(n, width), n, width),
            cx,
        );
    }

    fn canvas_x(&self, position: Point<Pixels>) -> f32 {
        (position.x - self.canvas.get().origin.x).as_f32()
    }

    /// One step of a drag that started on the canvas, wherever the pointer is now.
    fn drag_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(from) = self.drag_x.replace(x) {
            let dx = (x - from).as_f32();
            self.change_view(|view, n, width| view.pan(dx, n, width), cx);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(16.));
        let (dx, dy) = (delta.x.as_f32(), delta.y.as_f32());
        if event.modifiers.control || event.modifiers.platform {
            let anchor = self.canvas_x(event.position);
            self.change_view(
                |view, n, width| view.zoom((dy / SCROLL_ZOOM).exp(), anchor, n, width),
                cx,
            );
        } else {
            let pan = if dx.abs() >= dy.abs() { dx } else { dy };
            self.change_view(|view, n, width| view.pan(pan, n, width), cx);
        }
    }

    fn on_pinch(&mut self, event: &PinchEvent, cx: &mut Context<Self>) {
        let anchor = self.canvas_x(event.position);
        self.change_view(
            |view, n, width| view.zoom(1. + event.delta, anchor, n, width),
            cx,
        );
    }

    fn colors(&self, cx: &App) -> Colors {
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        Colors {
            averages: volume::colors(theme.mode.is_dark()),
            up: tokens.market_up.hsla(),
            down: tokens.market_down.hsla(),
            grid: theme.border.opacity(0.72),
            axis_line: theme.border,
            axis_text: theme.muted_foreground,
            crosshair: theme.muted_foreground.opacity(0.6),
            secondary: theme.muted_foreground,
            tag: theme.foreground,
            tag_text: theme.background,
        }
    }

    fn local_ms(&self, time: u64) -> i64 {
        let offset = Timestamp::from_millisecond(time as i64)
            .map_or(0, |ts| self.tz.to_offset(ts).seconds());
        time as i64 + i64::from(offset) * 1000
    }

    fn price_decimals(&self, cx: &App) -> u32 {
        let name = self.selected.read(cx).name();
        self.markets
            .read(cx)
            .market(name)
            .map_or(2, |market| market.price_decimals())
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let starred = INTERVALS.iter().filter(|interval| interval.starred);
        let more_active = !self.interval.starred;
        let more_label = if more_active {
            self.interval.label
        } else {
            "More"
        };
        let theme = cx.theme();
        let current = self.interval;
        let chart_type = self.chart_type;
        let this = cx.entity().downgrade();
        let types = this.clone();
        h_flex()
            .id("chart-toolbar")
            .flex_none()
            .h(px(33.))
            .pl_2()
            .pr(px(34.))
            .overflow_x_scroll()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(starred.map(|interval| {
                Button::new(SharedString::from(format!(
                    "chart-interval-{}",
                    interval.label
                )))
                .ghost()
                .xsmall()
                .px_1p5()
                .h(px(24.))
                .accessibility_label(interval.label)
                .child(
                    div()
                        .text_xs()
                        .text_color(if current == interval {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        })
                        .font_weight(if current == interval {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(interval.label),
                )
                .aria_selected(self.interval == interval)
                .on_click(cx.listener(move |this, _, _, cx| this.set_interval(interval, cx)))
            }))
            .child(
                Button::new("chart-interval-more")
                    .ghost()
                    .xsmall()
                    .px_1()
                    .h(px(24.))
                    .accessibility_label(more_label)
                    .tooltip("More intervals")
                    .child(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(more_active, |label| label.child(more_label))
                            .child(icons::caret_down(12., theme.muted_foreground)),
                    )
                    .aria_selected(more_active)
                    .dropdown_menu(move |menu, _, _| {
                        INTERVALS.iter().filter(|interval| !interval.starred).fold(
                            menu,
                            |menu, interval| {
                                let this = this.clone();
                                menu.item(
                                    PopupMenuItem::new(interval.label)
                                        .checked(current == interval)
                                        .on_click(move |_, _, cx| {
                                            this.update(cx, |chart, cx| {
                                                chart.set_interval(interval, cx)
                                            })
                                            .ok();
                                        }),
                                )
                            },
                        )
                    }),
            )
            .child(div().mx_1().h(px(12.)).w(px(1.)).bg(cx.theme().border))
            .child(
                Button::new("chart-type")
                    .ghost()
                    .xsmall()
                    .px_1()
                    .h(px(24.))
                    .accessibility_label(chart_type.label())
                    .child(
                        h_flex()
                            .gap_0p5()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .child(chart_type.label())
                            .child(icons::caret_down(11., theme.muted_foreground)),
                    )
                    .tooltip("Chart type")
                    .dropdown_menu(move |menu, _, _| {
                        ChartType::ALL.iter().fold(menu, |menu, kind| {
                            let this = types.clone();
                            let kind = *kind;
                            menu.item(
                                PopupMenuItem::new(kind.label())
                                    .checked(chart_type == kind)
                                    .on_click(move |_, _, cx| {
                                        this.update(cx, |chart, cx| chart.set_chart_type(kind, cx))
                                            .ok();
                                    }),
                            )
                        })
                    }),
            )
    }

    /// The candle the legend reads: the one under the pointer, else the latest.
    fn legend_index(&self, layout: Option<&Layout>) -> Option<usize> {
        let n = self.series.bars().len();
        layout
            .zip(self.pointer.filter(|_| self.drag_x.is_none()))
            .and_then(|(layout, pointer)| layout.candle_at(&self.viewport, pointer, n))
            .or_else(|| n.checked_sub(1))
    }

    fn legend(&self, layout: Option<&Layout>, cx: &App) -> Option<impl IntoElement + use<>> {
        let index = self.legend_index(layout)?;
        let bar = self.series.bars()[index];
        let width = layout.map_or(0., Layout::width);
        let decimals = self.price_decimals(cx);
        let theme = cx.theme();
        let tokens = theme::tokens(cx);
        let color = if bar.is_up() {
            tokens.market_up.hsla()
        } else {
            tokens.market_down.hsla()
        };
        let time = legend_time(self.local_ms(bar.time));
        let values = [
            ("O", legend_price(bar.open, decimals)),
            ("H", legend_price(bar.high, decimals)),
            ("L", legend_price(bar.low, decimals)),
            ("C", legend_price(bar.close, decimals)),
        ];
        let volume = legend_volume(bar.volume);
        let readout: SharedString = format!(
            "{time} {} Vol {volume}",
            values
                .iter()
                .map(|(name, value)| format!("{name} {value}"))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into();
        let muted = theme.muted_foreground;
        Some(
            h_flex()
                .id("chart-legend")
                .aria_label(readout)
                .test_support()
                .absolute()
                .top(px(7.))
                .left_3()
                .right(px(plot::price_axis_width(self.series.bars()) + 4.))
                .gap(px(if width > 440. { 15. } else { 9. }))
                .text_size(px(10.))
                .line_height(px(14.))
                .whitespace_nowrap()
                .overflow_hidden()
                .when(width >= 410., |row| {
                    row.child(div().text_color(muted).child(time))
                })
                .children(
                    values
                        .into_iter()
                        .filter(|(name, _)| width >= 288. || *name == "C")
                        .map(|(name, value)| {
                            h_flex()
                                .gap_0p5()
                                .child(div().text_color(muted).child(name))
                                .child(div().text_color(color).child(value))
                        }),
                )
                .when(width >= 350. || width < 288., |row| {
                    row.child(
                        h_flex()
                            .gap_1()
                            .text_color(muted)
                            .child("Vol")
                            .child(volume),
                    )
                }),
        )
    }

    fn volume_legend(&self, layout: &Layout, cx: &App) -> Option<impl IntoElement + use<>> {
        if layout.volume.size.height < px(42.) || layout.width() < 260. {
            return None;
        }
        let index = self.legend_index(Some(layout))?;
        let values = volume::at(self.series.bars(), index);
        let colors = volume::colors(cx.theme().mode.is_dark());
        let candle = self.series.bars()[index];
        let ink = self.colors(cx);
        let color = if candle.is_up() { ink.up } else { ink.down };
        let text = values
            .into_iter()
            .enumerate()
            .map(|(i, value)| {
                let value = value.map_or_else(|| "–".to_owned(), volume::amount);
                (format!("MA{} {value}", volume::PERIODS[i]), colors[i])
            })
            .chain([(format!("VOLUME {}", volume::amount(candle.volume)), color)])
            .collect::<Vec<_>>();
        let readout = text
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        let wide = layout.width() >= 430.;
        Some(
            h_flex()
                .id("chart-volume-legend")
                .aria_label(readout)
                .test_support()
                .absolute()
                .left_3()
                .right(layout.price_axis.size.width + px(4.))
                .top(layout.volume.top() - self.canvas.get().top() + px(7.))
                .gap(px(if wide { 15. } else { 9. }))
                .text_size(px(10.))
                .line_height(px(14.))
                .whitespace_nowrap()
                .overflow_hidden()
                .when(wide, |row| row.child("VOL(5,10,20)"))
                .children(
                    text.into_iter()
                        .enumerate()
                        .filter(|(i, _)| *i < volume::PERIODS.len() || layout.width() >= 340.)
                        .map(|(_, (label, color))| div().text_color(color).child(label)),
                ),
        )
    }

    /// The crosshair's price and time tags on the axes.
    fn crosshair_tags(&self, layout: &Layout, cx: &App) -> Vec<AnyElement> {
        // The canvas paints no crosshair mid-drag, so it hides no last-price tag then either.
        let Some(pointer) = self.pointer.filter(|_| self.drag_x.is_none()) else {
            return Vec::new();
        };
        let n = self.series.bars().len();
        let Some(index) = layout.candle_at(&self.viewport, pointer, n) else {
            return Vec::new();
        };
        let theme = cx.theme();
        let origin = self.canvas.get().origin;
        let tag = |id: &'static str, text: String| {
            let text = SharedString::from(text);
            div()
                .id(id)
                .aria_label(text.clone())
                .test_support()
                .absolute()
                .h(px(plot::PRICE_TAG_HEIGHT))
                .flex()
                .items_center()
                .px_1()
                .rounded(px(2.))
                .text_size(px(10.))
                .whitespace_nowrap()
                .bg(theme.foreground)
                .text_color(theme.background)
                .child(text)
        };
        let mut tags = Vec::new();
        if layout.candles.contains(&pointer) {
            let price = legend_price(layout.price_at(pointer.y), self.price_decimals(cx));
            tags.push(
                tag("chart-crosshair-price", price)
                    .left(layout.price_axis.origin.x - origin.x + px(1.))
                    .top(
                        (pointer.y - origin.y - px(plot::PRICE_TAG_HEIGHT / 2.))
                            .max(px(0.))
                            .min(
                                (layout.candles.size.height - px(plot::PRICE_TAG_HEIGHT))
                                    .max(px(0.)),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let x = layout.x_of(&self.viewport, index, n) - origin.x;
        let time = legend_time(self.local_ms(self.series.bars()[index].time));
        tags.push(
            tag("chart-crosshair-time", time)
                .left(
                    (x - px(44.))
                        .min(layout.candles.size.width - px(90.))
                        .max(px(0.)),
                )
                .top(layout.time_axis.origin.y - origin.y + px(3.))
                .into_any_element(),
        );
        tags
    }

    /// The viewed account's lines on the market on screen.
    fn price_lines(&self, cx: &App) -> Vec<PriceLine> {
        let coin = self.selected.read(cx).name();
        let Some(market) = self.markets.read(cx).market(coin) else {
            return Vec::new();
        };
        let data = self.account.read(cx);
        price_lines(
            &data.positions().unwrap_or_default(),
            data.open_orders().unwrap_or_default(),
            coin,
            market.sz_decimals(),
            market.price_decimals(),
        )
    }

    /// Each line's tag at the right of the candle pane, as on the web: `chart-line-position`,
    /// `chart-line-liquidation` and `chart-line-order-<n>` in the open orders' order.
    fn line_tags(
        &self,
        layout: &Layout,
        lines: &[PriceLine],
        visible: &[(usize, overlay::Placed)],
        cx: &App,
    ) -> Vec<AnyElement> {
        if lines.is_empty() || layout.candles.size.height < px(LINE_TAG_HEIGHT) {
            return Vec::new();
        }
        let tokens = theme::tokens(cx);
        let origin = self.canvas.get().origin;
        let right = self.canvas.get().right() - layout.candles.right() + px(plot::LEVEL_GUTTER);
        let overflow = lines.len() - visible.len();
        let mut order_index = 0;
        let mut tags = Vec::with_capacity(visible.len() + 1);
        for &(index, placed) in visible {
            let line = &lines[index];
            let id = match line.kind {
                overlay::LineKind::Position => SharedString::from("chart-line-position"),
                overlay::LineKind::Liquidation => "chart-line-liquidation".into(),
                overlay::LineKind::Order => {
                    let id = format!("chart-line-order-{order_index}");
                    order_index += 1;
                    id.into()
                }
            };
            let color = if line.buy {
                tokens.market_up.hsla()
            } else {
                tokens.market_down.hsla()
            };
            let arrow = placed.edge.map(|edge| edge.arrow());
            let text: SharedString = arrow
                .into_iter()
                .chain([line.label.as_str(), line.price_text.as_str()])
                .collect::<Vec<_>>()
                .join(" ")
                .into();
            tags.push(
                h_flex()
                    .id(id)
                    .aria_label(text)
                    .test_support()
                    .absolute()
                    .right(right)
                    .top(placed.y - origin.y - px(LINE_TAG_HEIGHT / 2.))
                    .h(px(LINE_TAG_HEIGHT))
                    .max_w(layout.candles.size.width * 0.6)
                    .px_1()
                    .gap_1()
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .whitespace_nowrap()
                    .bg(theme::surface(cx))
                    .text_color(color)
                    .when(line.kind == overlay::LineKind::Position, |tag| {
                        tag.font_weight(FontWeight::SEMIBOLD)
                            .border_1()
                            .border_color(color.opacity(0.55))
                            .rounded(px(3.))
                    })
                    .children(arrow)
                    .child(div().min_w_0().truncate().child(line.label.clone()))
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(48.))
                            .text_right()
                            .child(line.price_text.clone()),
                    )
                    .into_any_element(),
            );
        }
        if overflow > 0 {
            let message = SharedString::from(format!("+{overflow} more levels"));
            tags.push(
                div()
                    .id("chart-line-overflow")
                    .aria_label(message.clone())
                    .test_support()
                    .absolute()
                    .right(right)
                    .top(layout.candles.bottom() - origin.y - px(LINE_TAG_HEIGHT))
                    .h(px(LINE_TAG_HEIGHT))
                    .px_1()
                    .bg(theme::surface(cx))
                    .text_size(px(10.))
                    .text_color(cx.theme().muted_foreground)
                    .child(message)
                    .into_any_element(),
            );
        }
        tags
    }

    fn scene(
        &self,
        layout: Layout,
        lines: &[PriceLine],
        visible: &[(usize, overlay::Placed)],
        cx: &App,
    ) -> Scene {
        let tokens = theme::tokens(cx);
        let leaders = visible
            .iter()
            .filter_map(|&(index, tag)| {
                let line = &lines[index];
                let level = layout.y_of(line.price);
                let color = if line.buy {
                    tokens.market_up.hsla()
                } else {
                    tokens.market_down.hsla()
                };
                (tag.edge.is_none() && (level - tag.y).abs() > px(1.))
                    .then_some((tag.y, level, color))
            })
            .collect();
        let price_lines = lines
            .iter()
            .filter(|line| (layout.low..=layout.high).contains(&line.price))
            .map(|line| {
                let color = if line.buy {
                    tokens.market_up.hsla()
                } else {
                    tokens.market_down.hsla()
                };
                (layout.y_of(line.price), color.opacity(line.line_alpha()))
            })
            .collect();
        let bars = self.series.bars();
        let from = layout.visible.start.saturating_sub(1);
        let on_screen = bars[from..layout.visible.end].to_vec();
        let local_times = on_screen
            .iter()
            .map(|bar| self.local_ms(bar.time))
            .collect();
        Scene {
            volume: volume::Volume::new(bars, layout.visible.clone()),
            n: bars.len(),
            bars: on_screen,
            local_times,
            viewport: self.viewport,
            interval_ms: self.interval.ms,
            chart_type: self.chart_type,
            price_decimals: self.price_decimals(cx),
            last: bars.last().copied(),
            crosshair: self.pointer.filter(|_| self.drag_x.is_none()),
            price_lines,
            leaders,
            colors: self.colors(cx),
            layout,
        }
    }

    fn status(&self) -> Option<String> {
        match &self.load {
            Load::Loading => Some("Loading candles".into()),
            Load::Failed(error) => Some(format!("Candles failed: {error}")),
            Load::Ready if self.series.bars().is_empty() => Some("No candles".into()),
            Load::Ready => None,
        }
    }
}

impl BasePanel for Chart {
    fn panel_name(&self) -> &'static str {
        "chart"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for Chart {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Chart"
    }
}

impl EventEmitter<PanelEvent> for Chart {}

impl Focusable for Chart {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Chart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = std::time::Instant::now();
        let name = self.selected.read(cx).name().clone();
        let label = self
            .markets
            .read(cx)
            .market(&name)
            .map_or(name.to_string(), chart_label);
        let title: SharedString = format!("{label} {}", self.interval.label).into();
        let lines = self.price_lines(cx);
        self.viewport.has_labels = !lines.is_empty();
        let canvas_bounds = self.canvas.get();
        let has_bars = !self.series.bars().is_empty();
        let layout = (has_bars && canvas_bounds.size.width > px(0.))
            .then(|| Layout::new(canvas_bounds, self.series.bars(), &self.viewport));
        let probe = self.stats.as_ref().map(|stats| {
            stats.probe(
                started,
                layout.as_ref().map_or(0, |l| l.visible.len()),
                self.drag_x.is_some(),
            )
        });
        let legend = self.legend(layout.as_ref(), cx);
        let volume_legend = layout
            .as_ref()
            .and_then(|layout| self.volume_legend(layout, cx));
        let visible = layout
            .as_ref()
            .map(|layout| {
                let last = self.series.bars().last().map_or(0., |bar| bar.close);
                overlay::labels(layout, &lines, last)
            })
            .unwrap_or_default();
        let line_tags = layout
            .as_ref()
            .map(|layout| self.line_tags(layout, &lines, &visible, cx))
            .unwrap_or_default();
        let tags = layout
            .as_ref()
            .map(|layout| self.crosshair_tags(layout, cx))
            .unwrap_or_default();
        let status = self.status().map(SharedString::from);
        let behind = has_bars && !self.viewport.follows_latest();

        let canvas_cell = self.canvas.clone();
        let entity = cx.entity();
        let plot = canvas(
            {
                let entity = entity.clone();
                move |bounds, _, cx| {
                    canvas_cell.set(bounds);
                    let chart = entity.read(cx);
                    let bars = chart.series.bars();
                    (!bars.is_empty()).then(|| {
                        let layout = Layout::new(bounds, bars, &chart.viewport);
                        chart.scene(layout, &lines, &visible, cx)
                    })
                }
            },
            move |_, scene, window, cx| {
                if let Some(scene) = scene {
                    scene.paint(window, cx);
                }
                // A drag keeps panning past the canvas edge, until the button comes up anywhere.
                // Registered every frame, so a release before the next frame still ends it.
                let moved = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.pressed_button == Some(MouseButton::Left)
                    {
                        moved.update(cx, |chart, cx| chart.drag_to(event.position.x, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        entity.update(cx, |chart, cx| {
                            if chart.drag_x.take().is_some() {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .size_full();

        div()
            .id("chart")
            .aria_label(title)
            .test_support()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by_key(ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by_key(1. / ZOOM_STEP, cx)))
            .on_action(cx.listener(|this, _: &BackToLatest, _, cx| {
                this.change_view(|view, _, _| view.back_to_latest(), cx)
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::surface(cx))
            .child(self.toolbar(cx))
            .child(
                div()
                    .id("chart-plot")
                    .test_support()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .cursor(if self.drag_x.is_some() {
                        CursorStyle::ClosedHand
                    } else {
                        CursorStyle::Crosshair
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.focus.focus(window, cx);
                            this.drag_x = Some(event.position.x);
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.pointer = Some(event.position);
                        cx.notify();
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !hovered {
                            this.pointer = None;
                            cx.notify();
                        }
                    }))
                    .on_scroll(cx.listener(|this, event, _, cx| this.on_scroll(event, cx)))
                    .on_pinch(cx.listener(|this, event, _, cx| this.on_pinch(event, cx)))
                    .child(plot)
                    .children(legend)
                    .children(volume_legend)
                    .children(line_tags)
                    .children(tags)
                    .when(behind, |plot| {
                        plot.child(
                            div()
                                .absolute()
                                .right(px(plot::price_axis_width(self.series.bars()) + 8.))
                                .bottom(px(plot::TIME_AXIS_HEIGHT + 8.))
                                .child(
                                    Button::new("chart-latest")
                                        .outline()
                                        .xsmall()
                                        .label("Latest")
                                        .tooltip("Back to the latest candle (End)")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.change_view(|view, _, _| view.back_to_latest(), cx)
                                        })),
                                ),
                        )
                    })
                    .children(status.map(|status| {
                        div()
                            .id("chart-status")
                            .aria_label(status.clone())
                            .test_support()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(status)
                    }))
                    .children(probe),
            )
    }
}

#[cfg(test)]
mod tests;
