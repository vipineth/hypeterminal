//! The chart panel: the selected market's candles for one interval, live.

mod feed;
mod series;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::*;
use ht_core::market::Market;
use tokio::sync::mpsc::UnboundedSender;

pub use feed::CandleSource;
use feed::{CandleUpdate, Interval, default_interval};
use series::{Merge, Series};

use crate::markets::{FRAME, Markets};
use crate::store::SelectedMarket;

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

/// The open stream for the market and interval on screen. Dropping it ends the feed.
struct Feed {
    coin: SharedString,
    _older: UnboundedSender<u64>,
    _pump: Task<()>,
}

pub struct Chart {
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    interval: &'static Interval,
    series: Series,
    load: Load,
    feed: Option<Feed>,
    focus: FocusHandle,
    _observers: Vec<Subscription>,
}

impl Chart {
    pub fn new(
        markets: Entity<Markets>,
        selected: Entity<SelectedMarket>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observers = vec![
            cx.observe(&selected, |this, _, cx| this.open_feed(cx)),
            cx.observe(&markets, |_, _, cx| cx.notify()),
        ];
        let mut chart = Self {
            markets,
            selected,
            interval: default_interval(),
            series: Series::default(),
            load: Load::Loading,
            feed: None,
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

    fn reopen(&mut self, coin: SharedString, cx: &mut Context<Self>) {
        self.feed = None;
        self.series = Series::default();
        self.load = Load::Loading;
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
                        batch.into_iter().for_each(|update| chart.apply(update));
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
            _older: stream.older,
            _pump: pump,
        });
    }

    fn apply(&mut self, update: CandleUpdate) {
        match update {
            CandleUpdate::History(bars) => {
                self.series = Series::new(bars);
                self.load = Load::Ready;
            }
            CandleUpdate::Live(bar) => {
                if self.load == Load::Ready && self.series.merge_live(bar) == Merge::Appended {
                    // The viewport follows appended candles once the plot lands.
                }
            }
            CandleUpdate::Older(bars) => {
                self.series.prepend(bars);
            }
            CandleUpdate::Failed(error) => self.load = Load::Failed(error),
        }
    }

    fn status(&self) -> String {
        match &self.load {
            Load::Loading => "Loading candles".into(),
            Load::Failed(error) => format!("Candles failed: {error}"),
            Load::Ready => match self.series.bars().last() {
                Some(last) => format!(
                    "{} candles, last close {}",
                    self.series.bars().len(),
                    last.close
                ),
                None => "No candles".into(),
            },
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
        let name = self.selected.read(cx).name().clone();
        let label = self
            .markets
            .read(cx)
            .market(&name)
            .map_or(name.to_string(), chart_label);
        let title: SharedString = format!("{label} {}", self.interval.label).into();
        let status: SharedString = self.status().into();
        div()
            .id("chart")
            .aria_label(title.clone())
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(title)
            .child(
                div()
                    .id("chart-status")
                    .aria_label(status.clone())
                    .test_support()
                    .child(status),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Entity, TestAppContext};
    use ht_core::market::{MetaPayloads, parse_markets};
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

    use super::feed::{CandleStream, CandleUpdate};
    use super::series::tests::bar;
    use super::{CandleSource, Chart, chart_label};
    use crate::markets::tests::fake_model;
    use crate::markets::{FRAME, Markets, MarketsUpdate};
    use crate::store::{SelectedMarket, Store};

    /// A stream the chart opened: coin, interval, and the sender a test feeds it through.
    type Open = (String, &'static str, UnboundedSender<CandleUpdate>);

    /// Every stream the chart opened.
    #[derive(Clone, Default)]
    pub struct Opened(Rc<RefCell<Vec<Open>>>);

    impl Opened {
        pub fn source(&self) -> CandleSource {
            let opened = self.clone();
            CandleSource::new(move |coin, interval| {
                let (tx, updates) = unbounded_channel();
                let (older, _) = unbounded_channel();
                opened
                    .0
                    .borrow_mut()
                    .push((coin.to_owned(), interval.label, tx));
                CandleStream { updates, older }
            })
        }

        pub fn keys(&self) -> Vec<(String, &'static str)> {
            self.0
                .borrow()
                .iter()
                .map(|(c, i, _)| (c.clone(), *i))
                .collect()
        }

        pub fn send(&self, index: usize, update: CandleUpdate) {
            self.0.borrow()[index].2.send(update).unwrap();
        }

        pub fn is_closed(&self, index: usize) -> bool {
            self.0.borrow()[index].2.is_closed()
        }
    }

    pub fn markets_and_selection(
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

    fn status(chart: &Entity<Chart>, cx: &mut TestAppContext) -> String {
        chart.read_with(cx, |chart, _| chart.status())
    }

    #[gpui_kit::test]
    fn history_then_live_candles_and_a_market_switch_drops_the_old_feed(cx: &mut TestAppContext) {
        let opened = Opened::default();
        cx.update(|cx| cx.set_global(opened.source()));
        let (markets, selected) = markets_and_selection(cx, "feed");
        let chart = cx.new(|cx| Chart::new(markets, selected.clone(), cx));
        assert_eq!(opened.keys(), [("BTC".to_owned(), "1h")]);
        assert_eq!(status(&chart, cx), "Loading candles");

        opened.send(0, CandleUpdate::History(vec![bar(0, 1.), bar(60_000, 2.)]));
        opened.send(0, CandleUpdate::Live(bar(60_000, 3.)));
        opened.send(0, CandleUpdate::Live(bar(120_000, 4.)));
        cx.run_until_parked();
        assert_eq!(status(&chart, cx), "3 candles, last close 4");

        selected.update(cx, |selected, cx| selected.select("ETH", cx));
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        assert_eq!(opened.keys()[1], ("ETH".to_owned(), "1h"));
        assert!(opened.is_closed(0), "the BTC feed is dropped");
        assert_eq!(status(&chart, cx), "Loading candles");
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
}
