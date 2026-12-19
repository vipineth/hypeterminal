//! A market's candles for one interval: history from `candleSnapshot`, merged with live candles
//! from the websocket the way the web chart does (klinecharts `_addData`).

use ht_hl::ws::types::Candle;

/// One candle as numbers. The web chart converts API strings the same way (`rawCandleToBar`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    /// Open time, ms since the epoch.
    pub time: u64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl Bar {
    /// `None` when a price does not parse. A volume that does not parse reads as 0.
    pub fn from_candle(candle: &Candle) -> Option<Self> {
        let number = |text: &str| text.parse::<f64>().ok().filter(|n| n.is_finite());
        Some(Self {
            time: candle.open_time,
            open: number(&candle.open)?,
            high: number(&candle.high)?,
            low: number(&candle.low)?,
            close: number(&candle.close)?,
            volume: number(&candle.volume).unwrap_or(0.),
        })
    }

    pub fn is_up(&self) -> bool {
        self.close >= self.open
    }
}

/// Parsed candles, oldest first, one per open time (the later copy wins).
pub fn bars(candles: &[Candle]) -> Vec<Bar> {
    let mut bars: Vec<Bar> = candles.iter().filter_map(Bar::from_candle).collect();
    bars.sort_by_key(|bar| bar.time);
    let mut unique: Vec<Bar> = Vec::with_capacity(bars.len());
    for bar in bars {
        match unique.last_mut() {
            Some(last) if last.time == bar.time => *last = bar,
            _ => unique.push(bar),
        }
    }
    unique
}

/// What a live candle did to the series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merge {
    /// Older than the last candle, or identical to it.
    Ignored,
    /// The last candle, updated.
    Replaced,
    /// A new candle after the last.
    Appended,
}

#[derive(Debug, Default)]
pub struct Series {
    bars: Vec<Bar>,
}

impl Series {
    pub fn new(bars: Vec<Bar>) -> Self {
        Self { bars }
    }

    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    /// Same open time replaces the last candle, a later one appends, an earlier one is dropped.
    pub fn merge_live(&mut self, bar: Bar) -> Merge {
        match self.bars.last_mut() {
            Some(last) if bar.time < last.time || *last == bar => Merge::Ignored,
            Some(last) if bar.time == last.time => {
                *last = bar;
                Merge::Replaced
            }
            _ => {
                self.bars.push(bar);
                Merge::Appended
            }
        }
    }

    /// Adds an older page in front. Candles at or after the first one already held are dropped.
    /// Returns how many were added.
    pub fn prepend(&mut self, older: Vec<Bar>) -> usize {
        let first = self.bars.first().map_or(u64::MAX, |bar| bar.time);
        let older: Vec<Bar> = older.into_iter().filter(|bar| bar.time < first).collect();
        let added = older.len();
        self.bars.splice(0..0, older);
        added
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn candle(t: u64, o: &str, h: &str, l: &str, c: &str, v: &str) -> Candle {
        Candle {
            open_time: t,
            close_time: t + 59_999,
            coin: "BTC".into(),
            interval: "1m".into(),
            open: o.into(),
            close: c.into(),
            high: h.into(),
            low: l.into(),
            volume: v.into(),
            trades: 1,
        }
    }

    pub fn bar(time: u64, close: f64) -> Bar {
        Bar {
            time,
            open: 100.,
            high: close.max(100.) + 1.,
            low: close.min(100.) - 1.,
            close,
            volume: 10.,
        }
    }

    #[test]
    fn candles_parse_like_the_web() {
        let parsed = Bar::from_candle(&candle(60_000, "1.5", "2", "1", "1.75", "12.5")).unwrap();
        assert_eq!(
            parsed,
            Bar {
                time: 60_000,
                open: 1.5,
                high: 2.,
                low: 1.,
                close: 1.75,
                volume: 12.5
            }
        );
        assert!(parsed.is_up());
        // A price that does not parse drops the candle; a bad volume reads as 0.
        assert_eq!(Bar::from_candle(&candle(0, "x", "2", "1", "1", "1")), None);
        assert_eq!(
            Bar::from_candle(&candle(0, "1", "2", "1", "NaN", "1")),
            None
        );
        assert_eq!(
            Bar::from_candle(&candle(0, "1", "2", "1", "1", "")).map(|b| b.volume),
            Some(0.)
        );
    }

    #[test]
    fn history_is_sorted_deduplicated_and_skips_bad_candles() {
        let history = bars(&[
            candle(180_000, "3", "3", "3", "3", "1"),
            candle(60_000, "1", "1", "1", "1", "1"),
            candle(120_000, "bad", "2", "2", "2", "1"),
            candle(120_000, "2", "2", "2", "2", "1"),
            candle(60_000, "1", "1", "1", "1.5", "1"),
        ]);
        let times: Vec<u64> = history.iter().map(|b| b.time).collect();
        assert_eq!(times, [60_000, 120_000, 180_000]);
        assert_eq!(history[0].close, 1.5, "the later copy of a candle wins");
    }

    #[test]
    fn a_live_candle_replaces_the_open_one_or_appends() {
        let mut series = Series::new(vec![bar(60_000, 100.), bar(120_000, 101.)]);

        assert_eq!(series.merge_live(bar(120_000, 102.)), Merge::Replaced);
        assert_eq!(series.bars().last().unwrap().close, 102.);
        assert_eq!(
            series.merge_live(bar(120_000, 102.)),
            Merge::Ignored,
            "identical"
        );
        assert_eq!(series.merge_live(bar(60_000, 90.)), Merge::Ignored, "older");
        assert_eq!(series.bars()[0].close, 100.);
        assert_eq!(series.merge_live(bar(180_000, 103.)), Merge::Appended);
        assert_eq!(series.bars().len(), 3);
    }

    #[test]
    fn the_first_live_candle_starts_an_empty_series() {
        let mut series = Series::default();
        assert_eq!(series.merge_live(bar(60_000, 1.)), Merge::Appended);
        assert_eq!(series.bars().len(), 1);
    }

    #[test]
    fn an_older_page_goes_in_front_without_overlap() {
        let mut series = Series::new(vec![bar(180_000, 3.), bar(240_000, 4.)]);
        let added = series.prepend(vec![bar(60_000, 1.), bar(120_000, 2.), bar(180_000, 9.)]);
        assert_eq!(added, 2);
        let closes: Vec<f64> = series.bars().iter().map(|b| b.close).collect();
        assert_eq!(closes, [1., 2., 3., 4.]);
    }
}
