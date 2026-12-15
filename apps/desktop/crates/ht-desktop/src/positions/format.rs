//! The account tables' formatters that `ht_core::display` does not carry yet: ports of
//! `formatLiquidationPrice`, `formatDateTime` and `formatDateTimeShort` in
//! `apps/terminal/src/lib/format.ts`, for `en-US`. Times are local, like the web.

use chrono::{DateTime, Datelike as _, FixedOffset, Local, TimeZone as _, Timelike as _};
use ht_core::account::to_number;
use ht_core::display::{FALLBACK, Locale, NumInput, NumberOpts, PriceOpts, format_price};

const LOCALE: Locale = Locale::EnUs;

fn price(value: &str, decimals: Option<u32>, compact: bool) -> String {
    let opts = PriceOpts {
        number: NumberOpts {
            decimals: decimals.map(|d| d.min(255) as u8),
            compact: compact.then_some(true),
            ..NumberOpts::default()
        },
        trim_zeros: None,
    };
    format_price(LOCALE, NumInput::Str(value), opts)
}

/// `formatLiquidationPrice`: compact from a million, at most 4 decimals from 100,000.
pub fn liquidation_price(value: Option<&str>, price_decimals: Option<u32>) -> String {
    let Some(value) = value else {
        return FALLBACK.into();
    };
    let Some(abs) = to_number(value).map(f64::abs) else {
        return FALLBACK.into();
    };
    if abs >= 1_000_000.0 {
        return price(value, price_decimals, true);
    }
    if abs >= 100_000.0
        && let Some(decimals) = price_decimals
    {
        return price(value, Some(decimals.min(4)), false);
    }
    price(value, price_decimals, false)
}

/// The UTC offset this machine's zone had at `epoch_ms`.
pub fn local_offset(epoch_ms: u64) -> FixedOffset {
    let ms = i64::try_from(epoch_ms).unwrap_or(i64::MAX);
    Local.timestamp_millis_opt(ms).single().map_or_else(
        || FixedOffset::east_opt(0).expect("zero offset"),
        |time| *time.offset(),
    )
}

fn at(epoch_ms: u64, offset: FixedOffset) -> Option<DateTime<FixedOffset>> {
    let ms = i64::try_from(epoch_ms).ok()?;
    offset.timestamp_millis_opt(ms).single()
}

/// `formatDateTime(ms, { dateStyle: "short", timeStyle: "short" })`: `1/5/26, 2:07 PM`.
pub fn date_time(epoch_ms: u64, offset: FixedOffset) -> String {
    let Some(time) = at(epoch_ms, offset) else {
        return FALLBACK.into();
    };
    let (pm, hour) = time.hour12();
    format!(
        "{}/{}/{:02}, {hour}:{:02} {}",
        time.month(),
        time.day(),
        time.year().rem_euclid(100),
        time.minute(),
        if pm { "PM" } else { "AM" }
    )
}

/// `formatDateTimeShort`: month, day, 24-hour time, `01/05, 14:07`.
pub fn date_time_short(epoch_ms: u64, offset: FixedOffset) -> String {
    let Some(time) = at(epoch_ms, offset) else {
        return FALLBACK.into();
    };
    format!(
        "{:02}/{:02}, {:02}:{:02}",
        time.month(),
        time.day(),
        time.hour(),
        time.minute()
    )
}

/// `formatDateTime` with two-digit day, month, hour, minute and second, four-digit year and a
/// 24-hour clock: `12/15/2026, 00:05:09`.
pub fn date_time_seconds(epoch_ms: u64, offset: FixedOffset) -> String {
    let Some(time) = at(epoch_ms, offset) else {
        return FALLBACK.into();
    };
    format!(
        "{:02}/{:02}/{}, {:02}:{:02}:{:02}",
        time.month(),
        time.day(),
        time.year(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

/// `formatClockDuration`: whole elapsed seconds as `HH:MM:SS`, hours unbounded.
pub fn clock_duration(ms: u64) -> String {
    let seconds = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// `formatDuration`: `45m`, `2h 5m`, `3d 4h`.
pub fn duration(minutes: u64) -> String {
    if minutes < 60 {
        return format!("{minutes}m");
    }
    if minutes < 1440 {
        let (hours, mins) = (minutes / 60, minutes % 60);
        return if mins > 0 {
            format!("{hours}h {mins}m")
        } else {
            format!("{hours}h")
        };
    }
    let (days, hours) = (minutes / 1440, minutes % 1440 / 60);
    if hours > 0 {
        format!("{days}d {hours}h")
    } else {
        format!("{days}d")
    }
}

/// `Number.prototype.toFixed(1)`: the exact binary value, with ties away from zero.
pub fn to_fixed_1(value: f64) -> String {
    let quarters = value.abs() * 4.0;
    let tie = quarters.fract() == 0.0 && quarters % 2.0 == 1.0;
    if tie {
        let rounded = (value.abs() * 10.0 + 0.5).floor() / 10.0;
        let sign = if value < 0.0 { "-" } else { "" };
        return format!("{sign}{rounded:.1}");
    }
    format!("{value:.1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc() -> FixedOffset {
        FixedOffset::east_opt(0).unwrap()
    }

    /// Strings from Node's `Intl.DateTimeFormat("en-US", …)` with `TZ=UTC`.
    #[test]
    fn dates_match_intl_en_us() {
        assert_eq!(date_time(1_797_294_677_475, utc()), "12/15/26, 12:31 AM");
        assert_eq!(date_time_short(1_797_294_677_475, utc()), "12/15, 00:31");
        let jan5 = 1_767_571_620_000; // 2026-01-05T00:07:00Z
        assert_eq!(date_time(jan5, utc()), "1/5/26, 12:07 AM");
        assert_eq!(date_time_short(jan5, utc()), "01/05, 00:07");
        let afternoon = jan5 + 14 * 3_600_000;
        assert_eq!(date_time(afternoon, utc()), "1/5/26, 2:07 PM");
        let east = FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
        assert_eq!(date_time_short(jan5, east), "01/05, 05:37");
    }

    /// Node's `Intl.DateTimeFormat("en-US", { day: "2-digit", month: "2-digit", year: "numeric",
    /// hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false, timeZone: "UTC" })`.
    #[test]
    fn twap_times_match_the_web() {
        let midnight = 1_797_293_109_000; // 2026-12-15T00:05:09Z
        assert_eq!(date_time_seconds(midnight, utc()), "12/15/2026, 00:05:09");
        let afternoon = 1_767_622_023_000; // 2026-01-05T14:07:03Z
        assert_eq!(date_time_seconds(afternoon, utc()), "01/05/2026, 14:07:03");
        assert_eq!(clock_duration(65_000), "00:01:05");
        assert_eq!(clock_duration(65_999), "00:01:05");
        assert_eq!(clock_duration(43_200_000), "12:00:00");
        assert_eq!(clock_duration(100 * 3_600_000), "100:00:00");
        for (minutes, text) in [
            (5, "5m"),
            (60, "1h"),
            (125, "2h 5m"),
            (720, "12h"),
            (1440, "1d"),
            (1500, "1d 1h"),
        ] {
            assert_eq!(duration(minutes), text);
        }
    }

    #[test]
    fn liquidation_prices_shorten_like_the_web() {
        assert_eq!(liquidation_price(None, Some(1)), "-");
        assert_eq!(liquidation_price(Some("abc"), Some(1)), "-");
        assert_eq!(liquidation_price(Some("1234567.8"), Some(1)), "$1.2M");
        assert_eq!(liquidation_price(Some("1234567.8"), None), "$1.23M");
        assert_eq!(
            liquidation_price(Some("483238.2049514725"), Some(5)),
            "$483,238.205"
        );
        assert_eq!(
            liquidation_price(Some("483238.2049514725"), None),
            "$483,238.2"
        );
        assert_eq!(liquidation_price(Some("62000.123"), Some(1)), "$62,000.1");
    }

    #[test]
    fn to_fixed_rounds_exact_ties_away_from_zero() {
        assert_eq!(to_fixed_1(0.25), "0.3");
        assert_eq!(to_fixed_1(-0.25), "-0.3");
        assert_eq!(to_fixed_1(1.75), "1.8");
        assert_eq!(to_fixed_1(0.35), "0.3", "0.35 is below the tie in binary");
        assert_eq!(to_fixed_1(12.345), "12.3");
    }
}
