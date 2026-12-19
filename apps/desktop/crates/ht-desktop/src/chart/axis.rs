//! Axis ticks and the chart's number and date formats, mirroring `lib/chart/kline-styles.ts` and
//! `lib/chart/format.ts`. Times are local, like the web; callers pass the UTC offset.

use super::feed::DAY;

/// Price labels at least this far apart.
const PRICE_TICK_SPACING: f32 = 36.;
/// Time labels at least this far apart.
const TIME_TICK_SPACING: f32 = 90.;

/// A round step near `raw`. Include 4 and 8 to avoid sparse grids on volatile markets.
pub fn nice_step(raw: f64) -> f64 {
    if !(raw.is_finite() && raw > 0.) {
        return 1.;
    }
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = [1., 2., 4., 5., 8., 10.]
        .into_iter()
        .find(|m| m * magnitude >= raw * (1. - 1e-9))
        .unwrap_or(10.);
    step * magnitude
}

/// Decimals that show every multiple of `step` exactly.
pub fn step_decimals(step: f64) -> usize {
    (-step.log10().floor()).clamp(0., 12.) as usize
}

/// Round prices between `low` and `high` for a pane `height` pixels tall, and their step.
pub fn price_ticks(low: f64, high: f64, height: f32) -> (Vec<f64>, f64) {
    let count = (height / PRICE_TICK_SPACING).floor().max(2.) as f64;
    let step = nice_step((high - low) / count);
    let first = (low / step).ceil() as i64;
    let last = (high / step).floor() as i64;
    let ticks = (first..=last).map(|k| k as f64 * step).collect();
    (ticks, step)
}

/// `value` to `decimals` places, halves away from zero like JS `toFixed` and `toLocaleString`
/// (Rust's formatter rounds them to even).
fn fixed(value: f64, decimals: usize) -> String {
    let scale = 10f64.powi(decimals as i32);
    format!("{:.*}", decimals, (value * scale).round() / scale)
}

/// `1,234.5`: grouped thousands, `decimals` fixed.
pub fn grouped(value: f64, decimals: usize) -> String {
    let text = fixed(value.abs(), decimals);
    let (int, frac) = text
        .split_once('.')
        .map_or((text.as_str(), None), |(i, f)| (i, Some(f)));
    let mut out = String::with_capacity(text.len() + int.len() / 3 + 1);
    if value < 0. && text.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
        out.push('-');
    }
    for (i, digit) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// The legend's price: `toLocaleString("en-US", {min: min(2, decimals), max: decimals})`.
pub fn legend_price(value: f64, price_decimals: u32) -> String {
    let max = price_decimals as usize;
    let min = max.min(2);
    let text = grouped(value, max);
    let Some((int, frac)) = text.split_once('.') else {
        return text;
    };
    let kept = frac.trim_end_matches('0');
    let frac = &frac[..kept.len().max(min)];
    if frac.is_empty() {
        int.to_owned()
    } else {
        format!("{int}.{frac}")
    }
}

/// The legend's volume, like the web's `formatVolume`.
pub fn legend_volume(volume: f64) -> String {
    if volume >= 1e6 {
        format!("{}M", fixed(volume / 1e6, 2))
    } else if volume >= 1e3 {
        format!("{}K", fixed(volume / 1e3, 1))
    } else {
        grouped(volume, 0)
    }
}

/// A local wall-clock time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

/// `local_ms` is ms since the epoch shifted by the UTC offset (Howard Hinnant's `civil_from_days`).
pub fn civil(local_ms: i64) -> Civil {
    let days = local_ms.div_euclid(DAY as i64);
    let minutes = local_ms.rem_euclid(DAY as i64) / 60_000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    Civil {
        year,
        month,
        day,
        hour: (minutes / 60) as u32,
        minute: (minutes % 60) as u32,
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The time axis: `Dec 15` for daily candles and on the first candle of a day, `14:05`
/// otherwise. The web dates only a candle at exactly midnight, which never comes in zones a
/// half hour off UTC (IST), so their axis showed no dates at all.
pub fn axis_time(local_ms: i64, previous_local_ms: i64, interval_ms: u64) -> String {
    let c = civil(local_ms);
    let new_day = local_ms.div_euclid(DAY as i64) != previous_local_ms.div_euclid(DAY as i64);
    if interval_ms >= DAY || new_day {
        format!("{} {}", MONTHS[c.month as usize - 1], c.day)
    } else {
        format!("{:02}:{:02}", c.hour, c.minute)
    }
}

/// The legend and crosshair: `12/15/26 14:05`.
pub fn legend_time(local_ms: i64) -> String {
    let c = civil(local_ms);
    format!(
        "{}/{}/{:02} {:02}:{:02}",
        c.month,
        c.day,
        c.year.rem_euclid(100),
        c.hour,
        c.minute
    )
}

/// How far apart time labels sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeStep {
    Ms(i64),
    Months(i64),
}

impl TimeStep {
    fn approx_ms(self) -> i64 {
        match self {
            Self::Ms(ms) => ms,
            Self::Months(n) => n * 30 * DAY as i64,
        }
    }

    fn bucket(self, local_ms: i64) -> i64 {
        match self {
            Self::Ms(ms) => local_ms.div_euclid(ms),
            Self::Months(n) => {
                let c = civil(local_ms);
                (c.year * 12 + i64::from(c.month) - 1).div_euclid(n)
            }
        }
    }
}

const STEPS: [TimeStep; 21] = {
    const M: i64 = 60_000;
    const H: i64 = 60 * M;
    const D: i64 = 24 * H;
    [
        TimeStep::Ms(M),
        TimeStep::Ms(2 * M),
        TimeStep::Ms(5 * M),
        TimeStep::Ms(10 * M),
        TimeStep::Ms(15 * M),
        TimeStep::Ms(30 * M),
        TimeStep::Ms(H),
        TimeStep::Ms(2 * H),
        TimeStep::Ms(3 * H),
        TimeStep::Ms(4 * H),
        TimeStep::Ms(6 * H),
        TimeStep::Ms(12 * H),
        TimeStep::Ms(D),
        TimeStep::Ms(2 * D),
        TimeStep::Ms(7 * D),
        TimeStep::Ms(14 * D),
        TimeStep::Months(1),
        TimeStep::Months(2),
        TimeStep::Months(3),
        TimeStep::Months(6),
        TimeStep::Months(12),
    ]
};

/// Candles that start a time label: the first candle of each round step that fits labels
/// `TIME_TICK_SPACING` apart. `local` holds the local open times of candles `first..`, and the
/// candle before `first` when there is one, so a label is never placed on a cut-off boundary.
pub fn time_ticks(local: &[i64], first: usize, bar_width: f32, interval_ms: u64) -> Vec<usize> {
    let min_bars = (TIME_TICK_SPACING / bar_width).ceil() as i64;
    let step = STEPS
        .into_iter()
        .find(|step| {
            step.approx_ms() >= interval_ms as i64
                && step.approx_ms() / interval_ms as i64 >= min_bars.max(1)
        })
        .unwrap_or(TimeStep::Months(12));
    let offset = usize::from(first > 0);
    let mut ticks: Vec<usize> = Vec::new();
    for (k, pair) in local.windows(2).enumerate() {
        let index = first + k + 1 - offset;
        if step.bucket(pair[0]) == step.bucket(pair[1])
            || ticks
                .last()
                .is_some_and(|last| ((index - last) as f32) * bar_width < TIME_TICK_SPACING * 0.6)
        {
            continue;
        }
        ticks.push(index);
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round() {
        assert_eq!(nice_step(0.7), 0.8);
        assert_eq!(nice_step(1.), 1.);
        assert_eq!(nice_step(1.2), 2.);
        assert_eq!(nice_step(3.), 4.);
        assert_eq!(nice_step(130.), 200.);
        assert!((nice_step(0.00031) - 0.0004).abs() < 1e-12);
        assert_eq!(step_decimals(200.), 0);
        assert_eq!(step_decimals(0.5), 1);
        assert_eq!(step_decimals(0.0005), 4);
    }

    #[test]
    fn price_ticks_are_multiples_of_the_step_inside_the_range() {
        let (ticks, step) = price_ticks(101_234., 102_987., 480.);
        assert_eq!(step, 200.);
        assert_eq!(ticks.first(), Some(&101_400.));
        assert_eq!(ticks.last(), Some(&102_800.));
        assert_eq!(ticks.len(), 8);

        let (ticks, step) = price_ticks(0.000_121, 0.000_189, 200.);
        assert!((step - 0.000_02).abs() < 1e-12);
        assert_eq!(ticks.len(), 3);
    }

    #[test]
    fn numbers_format_like_the_web_legend() {
        assert_eq!(grouped(1_234_567.891, 2), "1,234,567.89");
        assert_eq!(grouped(-1234., 0), "-1,234");
        assert_eq!(grouped(-0.001, 2), "0.00");
        assert_eq!(legend_price(101_234.5, 1), "101,234.5");
        assert_eq!(
            legend_price(101_234., 1),
            "101,234.0",
            "min(2, decimals) fixed"
        );
        assert_eq!(legend_price(0.123_400, 6), "0.1234");
        assert_eq!(legend_price(3.1, 4), "3.10");
        assert_eq!(legend_price(45., 0), "45");
        assert_eq!(legend_volume(1_234_567.), "1.23M");
        assert_eq!(legend_volume(12_345.), "12.3K");
        assert_eq!(
            legend_volume(1_250.),
            "1.3K",
            "halves round up, like toFixed"
        );
        assert_eq!(grouped(0.125, 2), "0.13");
        assert_eq!(legend_volume(999.4), "999");
    }

    #[test]
    fn dates_format_like_the_web() {
        // 2026-12-15 14:05 UTC.
        let t = 1_797_343_500_000;
        assert_eq!(
            civil(t),
            Civil {
                year: 2026,
                month: 12,
                day: 15,
                hour: 14,
                minute: 5
            }
        );
        assert_eq!(civil(0).year, 1970);
        assert_eq!(civil(951_782_400_000).day, 29, "2000-02-29");
        assert_eq!(legend_time(t), "12/15/26 14:05");
        assert_eq!(axis_time(t, t - 60_000, 60_000), "14:05");
        assert_eq!(axis_time(t, t - DAY as i64, DAY), "Dec 15");
        let half_past = t - (13 * 60 + 35) * 60_000; // 00:30, as hourly candles open in IST
        assert_eq!(
            axis_time(half_past, half_past - 3_600_000, 3_600_000),
            "Dec 15"
        );
        assert_eq!(
            axis_time(
                t - (14 * 60 + 5) * 60_000,
                t - (14 * 60 + 6) * 60_000,
                60_000
            ),
            "Dec 15",
            "midnight"
        );
    }

    #[test]
    fn time_ticks_land_on_round_steps() {
        let hour = 3_600_000_i64;
        // 1h candles from 2026-12-15 00:00, 10 px wide: labels every 12 h (9 bars are needed).
        let start = 1_797_292_800_000_i64;
        let local: Vec<i64> = (0..48).map(|i| start + i * hour).collect();
        assert_eq!(time_ticks(&local, 0, 10., hour as u64), [12, 24, 36]);
        // The same window seen from candle 5: the candle before it is passed along.
        assert_eq!(time_ticks(&local[4..], 5, 10., hour as u64), [12, 24, 36]);
        // Wide candles label every 2 h.
        assert_eq!(time_ticks(&local[..8], 0, 50., hour as u64), [2, 4, 6]);
    }

    #[test]
    fn monthly_steps_follow_the_calendar() {
        let day = DAY as i64;
        let start = 1_796_083_200_000_i64; // 2026-12-01
        let local: Vec<i64> = (0..70).map(|i| start + i * day).collect();
        // 1D candles 3 px wide need 30 days per label: monthly ticks on Jan 1 and Feb 1.
        assert_eq!(time_ticks(&local, 0, 3., DAY), [31, 62]);
    }
}
