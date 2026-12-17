use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::base::Root;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta,
    TestAppContext, Window, point, px, size,
};
use ht_core::market::{MetaPayloads, parse_markets};
use jiff::tz::TimeZone;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::feed::{CandleStream, CandleUpdate};
use super::plot::{ChartType, Layout};
use super::series::Bar;
use super::series::tests::bar;
use super::{CandleSource, Chart, bind_keys, chart_label};
use crate::markets::tests::fake_model;
use crate::markets::{FRAME, Markets, MarketsUpdate};
use crate::store::{SelectedMarket, Store};
use crate::theme;
use crate::user::AccountData;
use crate::user::feeds::UserFeeds;
use crate::user::feeds::fake::FakeUserFeeds;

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

/// Account data on fake streams, viewing nobody until a test watches an address.
fn account_data(cx: &mut TestAppContext) -> (Entity<AccountData>, Rc<FakeUserFeeds>) {
    let feeds = Rc::new(FakeUserFeeds::default());
    let data = cx.new(|cx| AccountData::new(None, Some(feeds.clone() as Rc<dyn UserFeeds>), cx));
    (data, feeds)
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
    account: Entity<AccountData>,
    feeds: Rc<FakeUserFeeds>,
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
    let (account, feeds) = account_data(cx);
    let chart = cx.new(|cx| Chart::new(markets, selected, account.clone(), cx));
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
        account,
        feeds,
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
    let (account, _feeds) = account_data(cx);
    let chart = cx.new(|cx| Chart::new(markets, selected.clone(), account, cx));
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
        assert_eq!(
            window.find("chart-volume-legend").label(),
            Some("MA5 1.297K · MA10 1.295K · MA20 1.29K · VOLUME 1.299K")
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
            window.find("chart-volume-legend").label(),
            Some("MA5 1.248K · MA10 1.246K · MA20 1.241K · VOLUME 1.25K")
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
    let distance = px(chart.bar_width(cx) * 90.);
    chart.update(cx, |window, cx| {
        window.drag(at, point(at.x + distance, at.y), cx);
        window.drag(at, point(at.x + distance, at.y), cx);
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

#[gpui_kit::test]
fn the_watched_accounts_position_and_orders_get_lines(cx: &mut TestAppContext) {
    use ht_core::signing::Address;
    use ht_core::wire_account::AllDexsClearinghouseState;
    use ht_hl::ws::user::{OpenOrders, UserData};
    use serde_json::json;

    use super::overlay::tests::{order, position};

    let chart = open_chart(cx, "lines");
    let tags = |cx: &mut TestAppContext| {
        chart.update(cx, |window, _| {
            [
                "chart-line-position",
                "chart-line-liquidation",
                "chart-line-order-0",
                "chart-line-order-1",
            ]
            .map(|id| {
                window
                    .try_find(id)
                    .and_then(|tag| tag.label().map(str::to_owned))
            })
        })
    };
    assert_eq!(tags(cx), [None, None, None, None], "nobody is viewed");

    let user = "0x010461c14e146ac35fe42271bdc1134ee31c703a";
    let address = Address::parse(user).unwrap();
    chart.account.update(cx, |data, cx| data.watch(address, cx));
    cx.run_until_parked();
    // On screen the candles run from about 309 to 401.5.
    let ledger: AllDexsClearinghouseState = serde_json::from_value(json!({
        "user": user,
        "clearinghouseStates": [["", {
            "marginSummary": {"accountValue": "0", "totalNtlPos": "0", "totalRawUsd": "0", "totalMarginUsed": "0"},
            "crossMarginSummary": {"accountValue": "0", "totalNtlPos": "0", "totalRawUsd": "0", "totalMarginUsed": "0"},
            "crossMaintenanceMarginUsed": "0", "withdrawable": "0", "time": 0,
            "assetPositions": [
                {"type": "oneWay", "position": position("ETH", "3", "2000", Some("1500"), "1")},
                {"type": "oneWay", "position": position("BTC", "0.5", "350", Some("1000"), "12.5")},
            ],
        }]],
    }))
    .unwrap();
    chart
        .feeds
        .send(UserData::AllDexsClearinghouseState(ledger));
    chart.feeds.send(UserData::OpenOrders(OpenOrders {
        dex: "ALL_DEXS".into(),
        user: user.into(),
        orders: vec![
            order("BTC", "B", "0.25", "340", "Limit", None),
            order("ETH", "A", "1", "2100", "Limit", None),
            order("BTC", "A", "0.25", "120", "Stop Market", Some("120")),
        ],
    }));
    cx.executor().advance_clock(FRAME);
    cx.run_until_parked();
    assert_eq!(
        tags(cx),
        [
            Some("Long 0.500 · +$12.50 350.000".to_owned()),
            Some("↑ Liq. 1000.000".to_owned()),
            Some("Limit Buy 0.250 340.000".to_owned()),
            Some("↓ SL 0.250 120.000".to_owned()),
        ]
    );
    // The entry and the limit buy draw a line across the pane; pinned lines draw none.
    let layout = chart.layout(cx);
    let lines = chart.update(cx, |window, _| {
        let scale = window.scale_factor();
        let rows = |price: f64| {
            let y = layout.y_of(price) * scale;
            window
                .painted_quads()
                .iter()
                .filter(|quad| {
                    (quad.bounds.origin.y.0 - y.as_f32()).abs() < 0.5
                        && quad.bounds.size.height.0 <= scale
                })
                .count()
        };
        (rows(350.), rows(340.), rows(1000.))
    });
    assert!(
        lines.0 > 50 && lines.1 > 50,
        "dashes across the pane: {lines:?}"
    );
    assert_eq!(lines.2, 0);
}

#[gpui_kit::test]
fn the_crosshair_tag_hides_the_last_price_tag_it_covers(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "covers");
    let layout = chart.layout(cx);
    let last = history().last().unwrap().close;
    let last_y = layout.last_tag_y(last);
    let tag_quads = |cx: &mut TestAppContext| {
        chart.update(cx, |window, _| {
            let scale = window.scale_factor();
            let x = (layout.price_axis.origin.x + px(1.)) * scale;
            let height = px(super::plot::PRICE_TAG_HEIGHT) * scale;
            let top = (last_y - px(super::plot::PRICE_TAG_HEIGHT / 2.)) * scale;
            window
                .painted_quads()
                .iter()
                .filter(|quad| {
                    (quad.bounds.origin.x.0 - x.as_f32()).abs() < 0.5
                        && (quad.bounds.origin.y.0 - top.as_f32()).abs() < 0.5
                        && (quad.bounds.size.height.0 - height.as_f32()).abs() < 0.5
                })
                // A rounded quad is painted in pieces, one per content mask.
                .map(|quad| quad.bounds.origin.y.0.to_bits())
                .collect::<HashSet<_>>()
                .len()
        })
    };
    assert_eq!(tag_quads(cx), 1, "the last-price tag");
    let x = layout.x_of(&chart.chart.read_with(cx, |c, _| c.viewport), 250, 300);
    chart.update(cx, |window, cx| {
        window.pointer_move(point(x, last_y + px(4.)), None, cx)
    });
    assert_eq!(tag_quads(cx), 0, "covered by the crosshair's tag");
    chart.update(cx, |window, _| {
        let tag = window.find("chart-crosshair-price");
        assert!(tag.label().is_some());
    });
    chart.update(cx, |window, cx| {
        window.pointer_move(point(x, last_y + px(60.)), None, cx)
    });
    assert_eq!(tag_quads(cx), 1, "clear of it again");
}

/// Quads on the candle pane in the up or down color, by shape: solid bodies wider than a wick,
/// outlined bodies, and one-pixel-tall ticks. gpui paints a plain outline as its full bounds once
/// per border strip, each clipped to that strip, so an outline counts once per piece.
#[derive(Debug, Default, PartialEq)]
struct Shapes {
    bodies: usize,
    outline_pieces: usize,
    ticks: usize,
    colored: usize,
}

fn shapes(chart: &Harness, cx: &mut TestAppContext) -> Shapes {
    let layout = chart.layout(cx);
    let colors = chart.chart.read_with(cx, |chart, cx| chart.colors(cx));
    chart.update(cx, |window, _| {
        let scale = window.scale_factor();
        let bottom = layout.candles.bottom().as_f32() * scale;
        let right = layout.candles.right().as_f32() * scale;
        let mut shapes = Shapes::default();
        for quad in window.painted_quads() {
            let (b, mask) = (quad.bounds, quad.content_mask.bounds);
            let colored = quad
                .background
                .as_solid()
                .is_some_and(|c| c == colors.up || c == colors.down);
            if !colored || b.origin.y.0 + b.size.height.0 > bottom + 0.5 || b.origin.x.0 > right {
                continue;
            }
            shapes.colored += 1;
            let strip = mask.size.width.0 <= scale + 0.5 && b.size.width.0 > scale + 0.5
                || mask.size.height.0 <= scale + 0.5 && b.size.height.0 > scale + 0.5;
            if strip {
                shapes.outline_pieces += 1;
            } else if b.size.width.0 > 1.5 * scale && b.size.height.0 > 1.5 * scale {
                shapes.bodies += 1;
            } else if b.size.height.0 <= scale && b.size.width.0 > scale {
                shapes.ticks += 1;
            }
        }
        shapes
    })
}

#[gpui_kit::test]
fn each_chart_type_paints_its_own_shapes(cx: &mut TestAppContext) {
    let chart = open_chart(cx, "types");
    let n = chart.visible(cx).len();
    chart.update(cx, |window, cx| {
        assert_eq!(window.find("chart-type").label(), Some("Candles"));
        window.click("chart-type", cx);
    });
    cx.run_until_parked();
    chart.update(cx, |window, _| {
        for label in ["Candles", "Hollow", "OHLC", "Area"] {
            assert!(
                !window.find_all_by_label(label).is_empty(),
                "{label} in the menu"
            );
        }
    });

    let candles = shapes(&chart, cx);
    assert!(
        candles.bodies >= n - 1 && candles.outline_pieces == 0,
        "{candles:?}"
    );
    let mut seen = vec![("Candles", candles)];
    for kind in [ChartType::Hollow, ChartType::Ohlc, ChartType::Area] {
        chart
            .chart
            .update(cx, |chart, cx| chart.set_chart_type(kind, cx));
        let shapes = shapes(&chart, cx);
        chart.update(cx, |window, _| {
            assert_eq!(window.find("chart-type").label(), Some(kind.label()))
        });
        seen.push((kind.label(), shapes));
    }
    let [_, (_, hollow), (_, ohlc), (_, area)] = &seen[..] else {
        unreachable!()
    };
    assert!(
        hollow.outline_pieces >= 2 * (n - 1) && hollow.bodies == 0,
        "{hollow:?}"
    );
    assert!(
        ohlc.ticks >= 2 * (n - 1) && ohlc.bodies == 0 && ohlc.outline_pieces == 0,
        "{ohlc:?}"
    );
    assert_eq!(area.colored, 0, "a path, not candles: {area:?}");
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
