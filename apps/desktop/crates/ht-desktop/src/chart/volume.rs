//! The web chart's VOL indicator. Each window ends at the candle in question,
//! including the current partial candle. Panning never resets a window.

use std::ops::Range;

use gpui_kit::{Hsla, rgb};

use super::series::Bar;

pub const PERIODS: [usize; 3] = [5, 10, 20];

pub fn colors(dark: bool) -> [Hsla; 3] {
    // KLineCharts' first three indicator colors, darkened on white.
    if dark {
        [0xff9600, 0x935ebd, 0x1677ff]
    } else {
        [0xa75a00, 0x7c43a2, 0x165fce]
    }
    .map(|color| rgb(color).into())
}

pub type Averages = [Option<f64>; 3];

pub fn at(bars: &[Bar], index: usize) -> Averages {
    let end = index + 1;
    PERIODS.map(|period| {
        let window = bars.get(end.checked_sub(period)?..end)?;
        Some(window.iter().map(|bar| bar.volume).sum::<f64>() / period as f64)
    })
}

/// Only visible candles need points, but the first average can include
/// high-volume bars to the left. Scale the pane to contain those lines too.
pub struct Volume {
    pub points: Vec<Averages>,
    pub max: f64,
}

impl Volume {
    pub fn new(bars: &[Bar], visible: Range<usize>) -> Self {
        let mut max = 0.0_f64;
        let points = visible
            .map(|index| {
                let values = at(bars, index);
                max = values
                    .iter()
                    .flatten()
                    .copied()
                    .fold(max.max(bars[index].volume), f64::max);
                values
            })
            .collect();
        Self { points, max }
    }
}

/// The indicator rounds to whole units, then to three decimals for compact units.
pub fn amount(value: f64) -> String {
    if value > 0. && value < 1. {
        return "<1".into();
    }
    let value = value.round();
    let (scale, unit) = if value >= 1e9 {
        (1e9, "B")
    } else if value >= 1e6 {
        (1e6, "M")
    } else if value >= 1e3 {
        (1e3, "K")
    } else {
        return format!("{value:.0}");
    };
    let number = format!("{:.3}", value / scale);
    format!(
        "{}{unit}",
        number.trim_end_matches('0').trim_end_matches('.')
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::series::tests::bar;

    #[test]
    fn windows_follow_the_hovered_bar_and_include_history_off_screen() {
        let mut bars: Vec<_> = (1..=24)
            .map(|i| Bar {
                volume: i as f64,
                ..bar(i, 10.)
            })
            .collect();
        assert_eq!(at(&bars, 3), [None; 3]);
        assert_eq!(at(&bars, 4), [Some(3.), None, None]);
        assert_eq!(at(&bars, 9), [Some(8.), Some(5.5), None]);
        let view = Volume::new(&bars, 19..21);
        assert_eq!(view.points[0], [Some(18.), Some(15.5), Some(10.5)]);
        assert_eq!(view.points[1], [Some(19.), Some(16.5), Some(11.5)]);
        assert_eq!(view.max, 21.);
        bars[18].volume += 1000.;
        assert_eq!(Volume::new(&bars, 19..21).max, 219.);
        assert_eq!(Volume::new(&bars, 0..0).max, 0.);
    }

    #[test]
    fn compact_volume_keeps_precision_without_trailing_zeros() {
        assert_eq!(amount(0.), "0");
        assert_eq!(amount(25.7), "26");
        assert_eq!(amount(5210.), "5.21K");
        assert_eq!(amount(1_234_000.), "1.234M");
        assert_eq!(amount(2e9), "2B");
    }
}
