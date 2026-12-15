//! Where candles come from: a `candleSnapshot` page of history, then the websocket candle feed,
//! and older pages on request. One task per market and interval; dropping its stream ends it.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::Global;
use ht_hl::info::{CandleRange, InfoClient, InfoError};
use ht_hl::ws::WsClient;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::series::{Bar, bars};
use crate::hl::Hyperliquid;

/// A chart interval: the web's `RESOLUTIONS` table (`lib/chart/resolution.ts`).
#[derive(Debug, PartialEq, Eq)]
pub struct Interval {
    /// What the toolbar shows, and the suffix of its element id (`chart-interval-1h`).
    pub label: &'static str,
    /// The `candleSnapshot` and websocket name.
    pub wire: &'static str,
    pub ms: u64,
    /// One of the web's favourite intervals, shown in the toolbar; the rest sit under "more".
    pub starred: bool,
}

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
pub const DAY: u64 = 24 * HOUR;

const fn interval(label: &'static str, wire: &'static str, ms: u64, starred: bool) -> Interval {
    Interval {
        label,
        wire,
        ms,
        starred,
    }
}

pub static INTERVALS: [Interval; 13] = [
    interval("1m", "1m", MINUTE, true),
    interval("3m", "3m", 3 * MINUTE, false),
    interval("5m", "5m", 5 * MINUTE, true),
    interval("15m", "15m", 15 * MINUTE, false),
    interval("30m", "30m", 30 * MINUTE, false),
    interval("1h", "1h", HOUR, true),
    interval("2h", "2h", 2 * HOUR, false),
    interval("4h", "4h", 4 * HOUR, true),
    interval("8h", "8h", 8 * HOUR, false),
    interval("12h", "12h", 12 * HOUR, false),
    interval("1D", "1d", DAY, true),
    interval("1W", "1w", 7 * DAY, false),
    interval("1M", "1M", 30 * DAY, false),
];

/// The web's `DEFAULT_INTERVAL` (resolution "60").
pub fn default_interval() -> &'static Interval {
    &INTERVALS[5]
}

/// The web's `INITIAL_CANDLE_COUNT`: each page asks for this many intervals.
pub const PAGE_BARS: u64 = 500;
/// The web's `CANDLE_FETCH_RETRY_DELAYS_MS`, after a first immediate try.
const RETRY_DELAYS: [Duration; 2] = [Duration::from_millis(750), Duration::from_millis(2000)];

#[derive(Debug, Clone, PartialEq)]
pub enum CandleUpdate {
    History(Vec<Bar>),
    /// The page before the oldest candle held. Empty means there is no more (or it failed).
    Older(Vec<Bar>),
    Live(Bar),
    Failed(String),
}

/// One market and interval's candles. Dropping it unsubscribes the feed.
pub struct CandleStream {
    pub updates: UnboundedReceiver<CandleUpdate>,
    /// Ask for the page that ends before this open time (ms).
    pub older: UnboundedSender<u64>,
}

type Open = dyn Fn(&str, &'static Interval) -> CandleStream;

/// Opens candle streams. The app installs the network one; tests install fakes.
#[derive(Clone)]
pub struct CandleSource(Rc<Open>);

impl Global for CandleSource {}

impl CandleSource {
    pub fn new(open: impl Fn(&str, &'static Interval) -> CandleStream + 'static) -> Self {
        Self(Rc::new(open))
    }

    pub fn open(&self, coin: &str, interval: &'static Interval) -> CandleStream {
        (self.0)(coin, interval)
    }

    /// The network, or with `HT_CHART_BENCH=<n>` a synthetic market of `n` candles that ticks
    /// every frame, for measuring the chart.
    pub fn for_app(hyperliquid: &Hyperliquid) -> Self {
        match std::env::var("HT_CHART_BENCH")
            .ok()
            .and_then(|n| n.parse().ok())
        {
            Some(count) => Self::synthetic(count),
            None => Self::network(hyperliquid),
        }
    }

    fn synthetic(count: u64) -> Self {
        Self::new(move |_, interval| {
            let (tx, updates) = unbounded_channel();
            let (older, _) = unbounded_channel();
            let step = interval.ms;
            std::thread::spawn(move || {
                let mut seed = 0x2545_f491_4f6c_dd1d_u64;
                let mut noise = move || {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    (seed % 2001) as f64 / 1000. - 1.
                };
                let start = now_ms() / step * step - (count - 1) * step;
                let mut price = 100_000.;
                let mut history = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let open = price;
                    price += noise() * 150.;
                    let (high, low) = (
                        open.max(price) + noise().abs() * 80.,
                        open.min(price) - noise().abs() * 80.,
                    );
                    history.push(Bar {
                        time: start + i * step,
                        open,
                        high,
                        low,
                        close: price,
                        volume: 50. + noise().abs() * 400.,
                    });
                }
                let mut last = *history.last().expect("count > 0");
                if tx.send(CandleUpdate::History(history)).is_err() {
                    return;
                }
                for tick in 1.. {
                    std::thread::sleep(Duration::from_millis(16));
                    if tick % 60 == 0 {
                        last = Bar {
                            time: last.time + step,
                            open: last.close,
                            high: last.close,
                            low: last.close,
                            close: last.close,
                            volume: 0.,
                        };
                    }
                    last.close += noise() * 20.;
                    last.high = last.high.max(last.close);
                    last.low = last.low.min(last.close);
                    last.volume += noise().abs();
                    if tx.send(CandleUpdate::Live(last)).is_err() {
                        return;
                    }
                }
            });
            CandleStream { updates, older }
        })
    }

    pub fn network(hyperliquid: &Hyperliquid) -> Self {
        let (runtime, info, ws) = (
            hyperliquid.runtime.clone(),
            hyperliquid.info.clone(),
            hyperliquid.ws.clone(),
        );
        Self::new(move |coin, interval| {
            let (tx, updates) = unbounded_channel();
            let (older, older_rx) = unbounded_channel();
            runtime.spawn(stream(
                info.clone(),
                ws.clone(),
                coin.to_owned(),
                interval,
                tx,
                older_rx,
            ));
            CandleStream { updates, older }
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

async fn page(
    info: &InfoClient,
    coin: &str,
    interval: &Interval,
    end_time: u64,
) -> Result<Vec<Bar>, InfoError> {
    let candles = info
        .candle_snapshot(CandleRange {
            coin: coin.to_owned(),
            interval: interval.wire.to_owned(),
            start_time: end_time.saturating_sub(PAGE_BARS * interval.ms),
            end_time,
        })
        .await?;
    Ok(bars(&candles))
}

async fn history(info: &InfoClient, coin: &str, interval: &Interval) -> Result<Vec<Bar>, String> {
    let mut result = page(info, coin, interval, now_ms()).await;
    for delay in RETRY_DELAYS {
        if result.is_ok() {
            break;
        }
        tokio::time::sleep(delay).await;
        result = page(info, coin, interval, now_ms()).await;
    }
    result.map_err(|error| error.to_string())
}

/// Subscribes before the snapshot so no candle falls between the two: live candles queue in the
/// feed while history loads, then merge on top of it.
async fn stream(
    info: InfoClient,
    ws: Arc<WsClient>,
    coin: String,
    interval: &'static Interval,
    tx: UnboundedSender<CandleUpdate>,
    mut older: UnboundedReceiver<u64>,
) {
    let mut live = ws.candle(&coin, interval.wire);
    let first = tokio::select! {
        _ = tx.closed() => return,
        result = history(&info, &coin, interval) => result,
    };
    let first = match first {
        Ok(bars) => CandleUpdate::History(bars),
        Err(error) => CandleUpdate::Failed(error),
    };
    if tx.send(first).is_err() {
        return;
    }
    loop {
        let update = tokio::select! {
            _ = tx.closed() => return,
            candle = live.recv() => match candle {
                Some(candle) => match Bar::from_candle(&candle) {
                    Some(bar) => CandleUpdate::Live(bar),
                    None => continue,
                },
                None => return,
            },
            Some(end_time) = older.recv() => {
                // The web's forward load: the page before `end_time`, never `end_time` itself.
                let page = page(&info, &coin, interval, end_time).await;
                let bars = page
                    .inspect_err(|error| eprintln!("older candles for {coin}: {error}"))
                    .unwrap_or_default();
                CandleUpdate::Older(bars.into_iter().filter(|bar| bar.time < end_time).collect())
            }
        };
        if tx.send(update).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_match_the_web() {
        let labels: Vec<&str> = INTERVALS.iter().map(|i| i.label).collect();
        assert_eq!(
            labels,
            [
                "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "8h", "12h", "1D", "1W", "1M"
            ]
        );
        let starred: Vec<&str> = INTERVALS
            .iter()
            .filter(|i| i.starred)
            .map(|i| i.label)
            .collect();
        assert_eq!(
            starred,
            ["1m", "5m", "1h", "4h", "1D"],
            "CHART_FAVORITE_INTERVALS"
        );
        assert_eq!(default_interval().label, "1h");
        let wires: Vec<&str> = INTERVALS.iter().map(|i| i.wire).collect();
        assert_eq!(
            wires,
            [
                "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "8h", "12h", "1d", "1w", "1M"
            ]
        );
        assert_eq!(INTERVALS[12].ms, 30 * DAY);
    }
}
