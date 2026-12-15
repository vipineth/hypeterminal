use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::base::Root;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta,
    TestAppContext, Window, point, px, size,
};
use ht_core::market::{MetaPayloads, parse_markets};
use jiff::tz::TimeZone;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::feed::{CandleStream, CandleUpdate};
use super::plot::Layout;
use super::series::Bar;
use super::series::tests::bar;
use super::{CandleSource, Chart, bind_keys, chart_label};
use crate::markets::tests::fake_model;
use crate::markets::{FRAME, Markets, MarketsUpdate};
use crate::store::{SelectedMarket, Store};
use crate::theme;

/// A stream the chart opened: coin, interval, the sender a test feeds it through, and the
/// requests for older pages the chart made.
struct Open {
    coin: String,
    interval: &'static str,
    updates: UnboundedSender<CandleUpdate>,
    older: UnboundedReceiver<u64>,
}

/// Every stream the chart opened.
#[derive(Clone, Default)]
struct Opened(Rc<RefCell<Vec<Open>>>);

impl Opened {
    fn source(&self) -> CandleSource {
        let opened = self.clone();
        CandleSource::new(move |coin, interval| {
            let (updates, updates_rx) = unbounded_channel();
            let (older_tx, older) = unbounded_channel();
            opened.0.borrow_mut().push(Open {
                coin: coin.to_owned(),
                interval: interval.label,
                updates,
                older,
            });
            CandleStream {
                updates: updates_rx,
                older: older_tx,
            }
        })
    }

    fn keys(&self) -> Vec<(String, &'static str)> {
        self.0
            .borrow()
            .iter()
            .map(|open| (open.coin.clone(), open.interval))
            .collect()
    }

    fn send(&self, index: usize, update: CandleUpdate) {
        self.0.borrow()[index].updates.send(update).unwrap();
    }

    fn is_closed(&self, index: usize) -> bool {
        self.0.borrow()[index].updates.is_closed()
    }

    fn older_requests(&self, index: usize) -> Vec<u64> {
        let mut requests = Vec::new();
        while let Ok(end) = self.0.borrow_mut()[index].older.try_recv() {
            requests.push(end);
        }
        requests
    }
}

fn markets_and_selection(
    cx: &mut TestAppContext,
    name: &str,
) -> (Entity<Markets>, Entity<SelectedMarket>) {
    let (tx, rx) = unbounded_channel();
    tx.send(MarketsUpdate::Model(fake_model())).unwrap();
    let markets = cx.new(|cx| Markets::new(rx, cx));
    let dir = std::env::temp_dir().join(format!("ht-chart-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let selected = cx.new(|_| SelectedMarket::new(Store::in_dir(&dir)));
    (markets, selected)
}

/// 300 one-minute candles with distinct prices, from 2026-12-15 00:00 UTC.
fn history() -> Vec<Bar> {
    let start = 1_797_292_800_000;
    (0..300)
        .map(|i| Bar {
            time: start + i * 60_000,
            open: 100. + i as f64,
            high: 102.5 + i as f64,
            low: 99.25 + i as f64,
            close: 101. + i as f64,
            volume: 1_000. + i as f64,
        })
        .collect()
}

struct Harness {
    window: AnyWindowHandle,
    chart: Entity<Chart>,
    opened: Opened,
}

/// The chart alone in a window, on a fake source, with history loaded and UTC times.
fn open_chart(cx: &mut TestAppContext, name: &str) -> Harness {
    open_chart_sized(cx, name, px(600.))
}

fn open_chart_sized(cx: &mut TestAppContext, name: &str, height: Pixels) -> Harness {
    let opened = Opened::default();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx);
        bind_keys(cx);
        cx.set_global(opened.source());
    });
    let (markets, selected) = markets_and_selection(cx, name);
    cx.run_until_parked();
    let chart = cx.new(|cx| Chart::new(markets, selected, cx));
    chart.update(cx, |chart, _| chart.tz = TimeZone::UTC);
    let view = chart.clone();
    let window = cx.open_window(size(px(1000.), height), |window, cx| {
        Root::new(view, window, cx)
    });
    opened.send(0, CandleUpdate::History(history()));
    cx.run_until_parked();
    Harness {
        window: window.into(),
        chart,
        opened,
    }
}

impl Harness {
    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R,
    ) -> R {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx)
        })
        .unwrap()
    }

    fn layout(&self, cx: &mut TestAppContext) -> Layout {
        self.chart.read_with(cx, |chart, _| {
            Layout::new(chart.canvas.get(), chart.series.bars(), &chart.viewport)
        })
    }

    /// The window position over the middle of candle `index`'s body.
    fn over_candle(&self, index: usize, cx: &mut TestAppContext) -> Point<Pixels> {
        let layout = self.layout(cx);
        self.chart.read_with(cx, |chart, _| {
            let bar = chart.series.bars()[index];
            let n = chart.series.bars().len();
            point(
                layout.x_of(&chart.viewport, index, n),
                layout.y_of((bar.open + bar.close) / 2.),
            )
        })
    }

    fn bar_width(&self, cx: &mut TestAppContext) -> f32 {
        self.chart
            .read_with(cx, |chart, _| chart.viewport.bar_width)
    }

    fn visible(&self, cx: &mut TestAppContext) -> std::ops::Range<usize> {
        self.layout(cx).visible
    }
}

#[gpui_kit::test]
fn history_then_live_candles_and_a_market_switch_drops_the_old_feed(cx: &mut TestAppContext) {
    let opened = Opened::default();
    cx.update(|cx| cx.set_global(opened.source()));
    let (markets, selected) = markets_and_selection(cx, "feed");
    let chart = cx.new(|cx| Chart::new(markets, selected.clone(), cx));
    let status = |cx: &mut TestAppContext| chart.read_with(cx, |chart, _| chart.status());
    let closes = |cx: &mut TestAppContext| {
        chart.read_with(cx, |chart, _| {
            chart
                .series
                .bars()
                .iter()
                .map(|b| b.close)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(opened.keys(), [("BTC".to_owned(), "1h")]);
    assert_eq!(status(cx).as_deref(), Some("Loading candles"));

    opened.send(0, CandleUpdate::History(vec![bar(0, 1.), bar(60_000, 2.)]));
    opened.send(0, CandleUpdate::Live(bar(60_000, 3.)));
    opened.send(0, CandleUpdate::Live(bar(120_000, 4.)));
    cx.run_until_parked();
    assert_eq!(status(cx), None);
    assert_eq!(closes(cx), [1., 3., 4.]);

    selected.update(cx, |selected, cx| selected.select("ETH", cx));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    assert_eq!(opened.keys()[1], ("ETH".to_owned(), "1h"));
    assert!(opened.is_closed(0), "the BTC feed is dropped");
    assert_eq!(status(cx).as_deref(), Some("Loading candles"));
    assert_eq!(closes(cx), Vec::<f64>::new());
}

#[gpui_kit::test]
fn an_interval_click_requests_its_history(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "interval");
    chart.update(cx, |window, cx| {
        assert_eq!(window.find("chart").label(), Some("BTC-USDC 1h"));
        assert_eq!(window.find("chart-interval-1h").selected(), Some(true));
        assert!(window.try_find("chart-legend").is_some());
        window.click("chart-interval-5m", cx);
    });
    cx.run_until_parked();
    assert_eq!(chart.opened.keys()[1], ("BTC".to_owned(), "5m"));
    assert!(chart.opened.is_closed(0), "the 1h feed is dropped");
    chart.update(cx, |window, _| {
        assert_eq!(window.find("chart").label(), Some("BTC-USDC 5m"));
        assert_eq!(window.find("chart-interval-5m").selected(), Some(true));
        assert_eq!(window.find("chart-status").label(), Some("Loading candles"));
        assert!(window.try_find("chart-legend").is_none());
    });

    chart.opened.send(1, CandleUpdate::History(history()));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    chart.update(cx, |window, _| {
        assert!(window.try_find("chart-status").is_none());
        assert!(window.try_find("chart-legend").is_some());
    });
}

#[gpui_kit::test]
fn the_legend_reads_the_hovered_candle(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "legend");
    chart.update(cx, |window, _| {
        assert_eq!(
            window.find("chart-legend").label(),
            Some("12/15/26 04:59 O 399.00 H 401.50 L 398.25 C 400.00 Vol 1.3K"),
            "the latest candle until the pointer is over one"
        );
    });

    let at = chart.over_candle(250, cx);
    chart.update(cx, |window, cx| {
        window.pointer_move(at, None, cx);
        assert_eq!(
            window.find("chart-legend").label(),
            Some("12/15/26 04:10 O 350.00 H 352.50 L 349.25 C 351.00 Vol 1.3K")
        );
        assert_eq!(
            window.find("chart-crosshair-time").label(),
            Some("12/15/26 04:10")
        );
        assert!(window.try_find("chart-crosshair-price").is_some());
    });
}

#[gpui_kit::test]
fn keys_zoom_and_dragging_pans_back_through_history(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "zoom");
    let start = chart.bar_width(cx);
    let at = chart.over_candle(290, cx);
    chart.update(cx, |window, cx| {
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
        window.press("+", cx);
    });
    let zoomed = chart.bar_width(cx);
    assert!(zoomed > start, "+ zooms in");
    chart.update(cx, |window, cx| window.press("shift-=", cx));
    assert!(
        chart.bar_width(cx) > zoomed,
        "so does shift-= on a US layout"
    );
    chart.update(cx, |window, cx| {
        window.press("-", cx);
        window.press("-", cx);
        window.press("-", cx);
    });
    assert!(chart.bar_width(cx) < start, "- zooms out");

    let before = chart.visible(cx);
    chart.update(cx, |window, cx| {
        assert!(window.try_find("chart-latest").is_none());
        window.drag(at, point(at.x + px(300.), at.y), cx);
    });
    let panned = chart.visible(cx);
    assert!(
        panned.start < before.start && panned.end < 300,
        "older candles: {panned:?}"
    );

    // A new candle arrives while panned away: the view holds still.
    chart.opened.send(
        0,
        CandleUpdate::Live(Bar {
            time: history().last().unwrap().time + 60_000,
            ..history()[0]
        }),
    );
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    assert_eq!(chart.visible(cx), panned);

    chart.update(cx, |window, cx| window.click("chart-latest", cx));
    assert_eq!(chart.visible(cx).end, 301, "back to the latest candle");
    chart.update(cx, |window, _| {
        assert!(window.try_find("chart-latest").is_none())
    });
}

#[gpui_kit::test]
fn scrolling_pans_and_scrolling_with_control_zooms(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "scroll");
    let before = chart.visible(cx);
    chart.update(cx, |window, cx| {
        window.scroll(
            "chart-plot",
            ScrollDelta::Pixels(point(px(160.), px(0.))),
            cx,
        );
    });
    let panned = chart.visible(cx);
    assert!(
        panned.start < before.start,
        "a swipe right shows older candles: {panned:?}"
    );

    let width = chart.bar_width(cx);
    chart.update(cx, |window, cx| {
        window.change_modifiers(
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            cx,
        );
        window.scroll(
            "chart-plot",
            ScrollDelta::Pixels(point(px(0.), px(100.))),
            cx,
        );
    });
    assert!(chart.bar_width(cx) > width, "control-scroll up zooms in");
    assert!(chart.visible(cx).len() < panned.len());
}

#[gpui_kit::test]
fn a_live_candle_after_a_gap_reloads_history(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "gap");
    let last = history().last().unwrap().time;
    chart
        .opened
        .send(0, CandleUpdate::Live(bar(last + 60_000, 1.)));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    assert_eq!(chart.opened.keys().len(), 1, "the next candle just appends");

    // The socket was down for two hours: the chart is on 1h candles.
    let later = last + 60_000 + 2 * 3_600_000;
    chart.opened.send(0, CandleUpdate::Live(bar(later, 1.)));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    assert_eq!(chart.opened.keys()[1], ("BTC".to_owned(), "1h"));
    assert!(chart.opened.is_closed(0));
}

#[gpui_kit::test]
fn a_pane_shorter_than_the_price_tag_still_paints(cx: &mut TestAppContext) {
    let chart = open_chart_sized(cx, "short", px(70.));
    chart.update(cx, |window, _| {
        assert!(window.try_find("chart-legend").is_some())
    });
}

#[gpui_kit::test]
fn panning_to_the_oldest_candles_asks_for_the_page_before(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "older");
    let first = history()[0].time;
    let at = chart.over_candle(290, cx);
    chart.update(cx, |window, cx| {
        window.drag(at, point(at.x + px(600.), at.y), cx);
        window.drag(at, point(at.x + px(600.), at.y), cx);
    });
    assert_eq!(
        chart.opened.older_requests(0),
        [first],
        "one request at a time"
    );

    let older: Vec<Bar> = (1..=100)
        .map(|i| bar(first - i * 60_000, 50.))
        .rev()
        .collect();
    let visible = chart.visible(cx);
    chart.opened.send(0, CandleUpdate::Older(older));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    let shifted = chart.visible(cx);
    assert_eq!(
        (shifted.start - 100, shifted.end - 100),
        (visible.start, visible.end),
        "the same candles stay on screen"
    );
}

/// `datafeed.test.ts`: chart labels over the mainnet fixture.
#[test]
fn chart_labels_match_the_web() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../terminal/fixtures/hl-mainnet-meta.json"
    );
    let payloads: MetaPayloads =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let model = parse_markets(&payloads);
    let label = |coin: &str| chart_label(model.market(coin).unwrap());

    assert_eq!(
        label("@232"),
        "HYPE/USDH",
        "a spot pair keeps its own quote"
    );
    assert_eq!(label("PURR/USDC"), "PURR/USDC");
    assert_eq!(label("@142"), "BTC/USDC");
    assert_eq!(label("BTC"), "BTC-USDC");
    assert_ne!(
        label("xyz:NVDA"),
        label("io:NVDA"),
        "the dex stays on a builder perp"
    );

    let mut seen = HashSet::new();
    let duplicates: Vec<String> = model
        .listed()
        .map(chart_label)
        .filter(|label| !seen.insert(label.clone()))
        .collect();
    assert_eq!(
        duplicates,
        Vec::<String>::new(),
        "every listed market has its own label"
    );
}
