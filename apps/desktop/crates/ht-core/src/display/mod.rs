//! Display strings, ported from `apps/terminal/src/lib/format.ts`. The web formats through
//! `Intl.NumberFormat` in the user's locale; this is that output for `en-US`, rounded the way ICU
//! rounds (shortest round-trip digits, ties away from zero).

mod calc;
mod digits;

use crate::big::Big;
pub use calc::{get_24h_change, get_avg_price, get_oi_usd, get_percent};
use digits::Digits;

/// `FALLBACK_VALUE_PLACEHOLDER` in `apps/terminal/src/config/app.ts`.
pub const FALLBACK: &str = "-";
/// `FORMAT_COMPACT_THRESHOLD`: compact notation only from this absolute value up.
pub const COMPACT_THRESHOLD: f64 = 10_000.0;
/// Intl refuses more fraction digits than this.
pub const MAX_FRACTION_DIGITS: u8 = 100;

/// The number format locale. Only `en-US` is ported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    #[default]
    EnUs,
}

/// A value as the web hands it to a formatter: an API string, a computed number, or nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NumInput<'a> {
    Str(&'a str),
    Num(f64),
    Missing,
}

impl<'a> From<&'a str> for NumInput<'a> {
    fn from(value: &'a str) -> Self {
        Self::Str(value)
    }
}

impl From<f64> for NumInput<'_> {
    fn from(value: f64) -> Self {
        Self::Num(value)
    }
}

impl<'a, T: Into<NumInput<'a>>> From<Option<T>> for NumInput<'a> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Missing, Into::into)
    }
}

/// Intl `signDisplay`. `formatPercent` defaults to `ExceptZero`, the rest to `Auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignDisplay {
    /// `-` on negatives, including -0 and negatives that round to zero.
    Auto,
    /// `+` or `-` unless the rounded value is zero.
    ExceptZero,
}

/// The `FormatOptions` every formatter takes: `decimals` and `compact`, plus the Intl options
/// the web passes through (`minimumFractionDigits`, `maximumFractionDigits`, `signDisplay`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NumberOpts {
    pub decimals: Option<u8>,
    pub compact: Option<bool>,
    pub min_fraction_digits: Option<u8>,
    pub max_fraction_digits: Option<u8>,
    pub sign_display: Option<SignDisplay>,
}

impl NumberOpts {
    pub fn decimals(decimals: u8) -> Self {
        Self {
            decimals: Some(decimals),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PriceOpts {
    pub number: NumberOpts,
    /// `false` keeps trailing zeros; anything else trims them.
    pub trim_zeros: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenOpts<'a> {
    pub number: NumberOpts,
    pub symbol: Option<&'a str>,
}

/// `parseNumberInput`: the number, and for strings the count of characters after the first `.`.
fn parse_input(value: NumInput) -> Option<(f64, Option<usize>)> {
    let (number, string_decimals) = match value {
        NumInput::Str(text) => {
            let trimmed = crate::js::trim(text);
            let number = Big::to_big(trimmed)
                .map(|big| big.to_number())
                .filter(|n| n.is_finite())?;
            let decimals = trimmed
                .find('.')
                .map_or(0, |at| trimmed[at + 1..].encode_utf16().count());
            (number, Some(decimals))
        }
        NumInput::Num(number) => (number, None),
        NumInput::Missing => return None,
    };
    number.is_finite().then_some((number, string_decimals))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Decimal,
    Currency,
    Percent,
}

#[derive(Debug, Clone, Copy)]
struct Spec {
    style: Style,
    min_fraction: usize,
    max_fraction: usize,
    compact: bool,
    except_zero: bool,
}

/// `buildNumberFormatOptions` + `mergeOptions`, then `Intl.NumberFormat("en-US").format`.
/// `min`, `max` and `compact` are the formatter's defaults, which `opts` overrides.
/// `None` where Intl would throw a `RangeError`.
fn intl(
    value: f64,
    style: Style,
    (min, max): (usize, usize),
    compact: bool,
    opts: NumberOpts,
) -> Option<String> {
    let default_sign = if style == Style::Percent {
        SignDisplay::ExceptZero
    } else {
        SignDisplay::Auto
    };
    let min_fraction = opts.min_fraction_digits.map_or(min, usize::from);
    let max_fraction = opts.max_fraction_digits.map_or(max, usize::from);
    let spec = Spec {
        style,
        min_fraction,
        max_fraction: max_fraction.max(min_fraction),
        compact: opts.compact.unwrap_or(compact) && value.abs() >= COMPACT_THRESHOLD,
        except_zero: opts.sign_display.unwrap_or(default_sign) == SignDisplay::ExceptZero,
    };
    let limit = usize::from(MAX_FRACTION_DIGITS);
    (spec.min_fraction <= limit && spec.max_fraction <= limit).then(|| format_en_us(value, spec))
}

/// ICU's en "short" compact units, by power of ten.
fn compact_multiplier(magnitude: i64) -> i64 {
    if magnitude < 3 {
        0
    } else {
        (magnitude / 3).min(4) * 3
    }
}

fn format_en_us(value: f64, spec: Spec) -> String {
    let mut digits = Digits::shortest(value);
    if spec.style == Style::Percent {
        digits.shift(2);
    }
    let mut multiplier = 0;
    if spec.compact && !digits.is_zero() {
        // ICU CompactHandler: scale by the unit of the unrounded magnitude, round, and rescale
        // once if rounding carried into the next unit.
        let magnitude = digits.magnitude();
        multiplier = compact_multiplier(magnitude);
        digits.shift(-multiplier);
        digits.round_half_expand(spec.max_fraction as i64);
        if !digits.is_zero() && digits.magnitude() != magnitude - multiplier {
            let next = compact_multiplier(magnitude + 1);
            if next != multiplier {
                digits.shift(multiplier - next);
                digits.round_half_expand(spec.max_fraction as i64);
                multiplier = next;
            }
        }
    } else {
        digits.round_half_expand(spec.max_fraction as i64);
    }

    let (integer, fraction) = digits.split(spec.min_fraction);
    // Compact notation groups only from five integer digits ("min2"); plain from four.
    let min_grouped = if spec.compact { 5 } else { 4 };
    let integer = if integer.len() >= min_grouped {
        group_thousands(&integer)
    } else {
        integer
    };
    let mut number = integer;
    if !fraction.is_empty() {
        number.push('.');
        number.push_str(&fraction);
    }
    number.push_str(match multiplier {
        3 => "K",
        6 => "M",
        9 => "B",
        12 => "T",
        _ => "",
    });

    let negative = value.is_sign_negative();
    let sign = if spec.except_zero {
        match (digits.is_zero(), negative) {
            (true, _) => "",
            (false, true) => "-",
            (false, false) => "+",
        }
    } else if negative {
        "-"
    } else {
        ""
    };
    match spec.style {
        Style::Decimal => format!("{sign}{number}"),
        Style::Currency => format!("{sign}${number}"),
        Style::Percent => format!("{sign}{number}%"),
    }
}

fn group_thousands(integer: &str) -> String {
    let mut out = String::with_capacity(integer.len() + integer.len() / 3);
    for (i, c) in integer.chars().enumerate() {
        if i > 0 && (integer.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `formatNumber`. Strings keep their own decimal count unless `decimals` is given; numbers get
/// 0 to 3 decimals.
pub fn format_number(_locale: Locale, value: NumInput, opts: NumberOpts) -> String {
    let Some((number, string_decimals)) = parse_input(value) else {
        return FALLBACK.into();
    };
    let decimals = opts.decimals.map(usize::from).or(string_decimals);
    let range = (decimals.unwrap_or(0), decimals.unwrap_or(3));
    intl(number, Style::Decimal, range, false, opts).unwrap_or_else(|| FALLBACK.into())
}

/// `formatUSD`: two decimals by default, compact from 10,000 unless `compact: false`.
pub fn format_usd(_locale: Locale, value: NumInput, opts: NumberOpts) -> String {
    let Some((number, _)) = parse_input(value) else {
        return FALLBACK.into();
    };
    let decimals = opts.decimals.map_or(2, usize::from);
    intl(number, Style::Currency, (decimals, decimals), true, opts)
        .unwrap_or_else(|| FALLBACK.into())
}

/// `formatPrice`: up to `decimals` (default 2), trailing zeros trimmed unless `trim_zeros: false`.
pub fn format_price(_locale: Locale, value: NumInput, opts: PriceOpts) -> String {
    let Some((number, _)) = parse_input(value) else {
        return FALLBACK.into();
    };
    let decimals = opts.number.decimals.map_or(2, usize::from);
    let min = if opts.trim_zeros == Some(false) {
        decimals
    } else {
        0
    };
    intl(number, Style::Currency, (min, decimals), false, opts.number)
        .unwrap_or_else(|| FALLBACK.into())
}

/// `formatToken`: exactly `decimals` (default 5), then ` symbol` when the symbol is non-empty.
pub fn format_token(_locale: Locale, value: NumInput, opts: TokenOpts) -> String {
    let Some((number, _)) = parse_input(value) else {
        return FALLBACK.into();
    };
    let decimals = opts.number.decimals.map_or(5, usize::from);
    let Some(text) = intl(
        number,
        Style::Decimal,
        (decimals, decimals),
        false,
        opts.number,
    ) else {
        return FALLBACK.into();
    };
    match opts.symbol {
        Some(symbol) if !symbol.is_empty() => format!("{text} {symbol}"),
        _ => text,
    }
}

/// `formatPercent`: takes a ratio (0.15 is 15%), two decimals by default, explicit `+`.
pub fn format_percent(_locale: Locale, value: NumInput, opts: NumberOpts) -> String {
    let Some((number, _)) = parse_input(value) else {
        return FALLBACK.into();
    };
    let decimals = opts.decimals.map_or(2, usize::from);
    intl(number, Style::Percent, (decimals, decimals), false, opts)
        .unwrap_or_else(|| FALLBACK.into())
}

/// `shortenAddress`: `0x1234...7890`. Lengths count UTF-16 units like JS.
pub fn shorten_address(address: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = address.encode_utf16().collect();
    if units.is_empty() || units.len() < start + end {
        return address.into();
    }
    let prefix = if address.starts_with("0x") {
        start + 2
    } else {
        start
    };
    let head = &units[..prefix.min(units.len())];
    // `slice(-0)` is the whole string.
    let tail = if end == 0 {
        &units[..]
    } else {
        &units[units.len() - end..]
    };
    format!(
        "{}...{}",
        String::from_utf16_lossy(head),
        String::from_utf16_lossy(tail)
    )
}

/// `toLocaleTimeString("en-US", { hour: "2-digit", minute: "2-digit", second: "2-digit" })` at a
/// fixed UTC offset: `02:30:45 PM`.
pub fn format_time_of_day(_locale: Locale, epoch_ms: i64, utc_offset_minutes: i32) -> String {
    let local_seconds = epoch_ms.div_euclid(1000) + i64::from(utc_offset_minutes) * 60;
    let of_day = local_seconds.rem_euclid(86_400);
    let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    let period = if hour < 12 { "AM" } else { "PM" };
    let hour12 = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour12:02}:{minute:02}:{second:02} {period}")
}
