//! Order book math and row strings, ported from `apps/terminal/src/lib/trade/orderbook.ts` and the
//! glue in `components/trade/orderbook/orderbook-panel.tsx` and `orderbook-row.tsx`.
//!
//! The panel aggregates on the server: it subscribes to `l2Book` with the `nSigFigs`/`mantissa`
//! of the chosen [`PriceGrouping`] and shows the levels as they arrive, 3 to 20 per side.
//! [`aggregate_levels`], [`tick_sizes`] and [`spread_info`] are ported for parity but the web
//! panel does not call them.

mod trades;

pub use trades::{
    ProcessedTrade, RawTrade, TradeRowText, TradeSide, process_trade, trade_row_text,
};

use serde::Deserialize;

use crate::big::{js_number_string, js_number_to_fixed};
use crate::display::{self, Locale, NumInput, NumberOpts};

/// Rows per side the panel shows at most and at least (`use-orderbook-rows.ts`).
pub const MAX_ROWS_PER_SIDE: usize = 20;
pub const MIN_ROWS_PER_SIDE: usize = 3;
/// Row height in CSS pixels that the web uses to fit rows into the panel.
pub const ROW_HEIGHT_PX: f32 = 19.0;
/// Fallbacks the panel uses before market info loads.
pub const DEFAULT_SZ_DECIMALS: u8 = 4;
pub const DEFAULT_PRICE_DECIMALS: u8 = 2;

/// One `l2Book` level as Hyperliquid sends it. Same shape as `ht_hl::ws::types::Level`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RawLevel {
    pub px: String,
    pub sz: String,
    pub n: u64,
}

/// What the panel reads from an `l2Book` frame: `[bids, asks]` best first, and the server spread
/// (present whenever `nSigFigs` is set, which the panel always does).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RawBook {
    pub levels: [Vec<RawLevel>; 2],
    #[serde(default)]
    pub spread: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookSide {
    Bid,
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BookLevel {
    pub price: f64,
    pub size: f64,
    /// Running size from the best level to this one.
    pub total: f64,
}

/// `processLevels`: the first `limit` levels (`None` or 0 is all) as numbers with running totals.
pub fn process_levels(raw: &[RawLevel], limit: Option<usize>) -> Vec<BookLevel> {
    let take = match limit {
        Some(limit) if limit > 0 => limit.min(raw.len()),
        _ => raw.len(),
    };
    let mut total = 0.0;
    raw[..take]
        .iter()
        .map(|level| {
            let price = crate::js::number(&level.px);
            let size = crate::js::number(&level.sz);
            total += size;
            BookLevel { price, size, total }
        })
        .collect()
}

/// `getMaxTotal`: the deeper side's last running total, the depth bar's 100%.
pub fn max_total(bids: &[BookLevel], asks: &[BookLevel]) -> f64 {
    let bid = bids.last().map_or(0.0, |level| level.total);
    let ask = asks.last().map_or(0.0, |level| level.total);
    js_max(bid, ask)
}

/// `Math.max` for two numbers: NaN wins, +0 beats -0.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == b {
        if a.is_sign_positive() { a } else { b }
    } else {
        a.max(b)
    }
}

/// Depth bar width in percent, as `orderbook-row.tsx` computes it.
pub fn depth_pct(total: f64, max_total: f64) -> f64 {
    if max_total > 0.0 {
        (total / max_total) * 100.0
    } else {
        0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpreadInfo {
    pub mid: f64,
    pub spread: f64,
    pub spread_pct: f64,
}

/// `getSpreadInfo`: `None` when either best price is missing, zero or NaN.
pub fn spread_info(bids: &[BookLevel], asks: &[BookLevel]) -> Option<SpreadInfo> {
    let truthy = |x: f64| x != 0.0 && !x.is_nan();
    let best_bid = bids
        .first()
        .map(|level| level.price)
        .filter(|&p| truthy(p))?;
    let best_ask = asks
        .first()
        .map(|level| level.price)
        .filter(|&p| truthy(p))?;
    let mid = (best_bid + best_ask) / 2.0;
    let spread = best_ask - best_bid;
    Some(SpreadInfo {
        mid,
        spread,
        spread_pct: (spread / mid) * 100.0,
    })
}

/// `getTickSizes`: six client-side ticks from a ten-thousandth of the price's power of ten.
pub fn tick_sizes(price: Option<f64>) -> Vec<f64> {
    let Some(price) = price.filter(|&p| p > 0.0) else {
        return Vec::new();
    };
    let magnitude = pow10(price.log10().floor());
    let base = magnitude / 10000.0;
    vec![
        base,
        base * 2.0,
        base * 5.0,
        base * 10.0,
        base * 100.0,
        base * 1000.0,
    ]
}

/// `aggregateLevels`: buckets prices down (bids) or up (asks) to `tick` and re-sums totals.
/// A zero or NaN tick returns the levels unchanged.
pub fn aggregate_levels(levels: &[BookLevel], tick: f64, side: BookSide) -> Vec<BookLevel> {
    if tick == 0.0 || tick.is_nan() || levels.is_empty() {
        return levels.to_vec();
    }
    // A JS Map keeps first-insertion order and treats -0 and +0 as one key.
    let mut grouped: Vec<(f64, f64)> = Vec::new();
    for level in levels {
        let key = match side {
            BookSide::Bid => (level.price / tick).floor() * tick,
            BookSide::Ask => (level.price / tick).ceil() * tick,
        };
        match grouped
            .iter_mut()
            .find(|(price, _)| *price == key || (price.is_nan() && key.is_nan()))
        {
            Some((_, size)) => *size += level.size,
            None => grouped.push((key, level.size)),
        }
    }
    grouped.sort_by(|a, b| {
        let (x, y) = match side {
            BookSide::Bid => (b.0, a.0),
            BookSide::Ask => (a.0, b.0),
        };
        x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut total = 0.0;
    grouped
        .into_iter()
        .map(|(price, size)| {
            total += size;
            BookLevel { price, size, total }
        })
        .collect()
}

/// A price grouping the panel offers: the `l2Book` subscription parameters and the dropdown label.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceGrouping {
    pub n_sig_figs: u8,
    pub mantissa: Option<u8>,
    pub tick_size: f64,
    /// Price decimals the rows show while this grouping is selected.
    pub decimals: u32,
    pub label: String,
    pub key: String,
}

/// `getPriceGroupingOptions(markPx)`: nSigFigs 5, 5 with mantissa 2, 5 with mantissa 5, 4, 3, 2,
/// sorted by tick size. The panel selects the first until the user picks another.
/// Empty when the mark is missing, non-positive or not finite, and where the web throws (marks
/// below about 1e-96, where the label would need more than 100 decimals).
pub fn price_grouping_options(mark_px: Option<f64>) -> Vec<PriceGrouping> {
    let Some(mid) = mark_px.filter(|m| m.is_finite() && *m > 0.0) else {
        return Vec::new();
    };
    let integer_digits = mid.log10().floor() + 1.0;
    let mut options = Vec::with_capacity(6);
    for (n_sig_figs, mantissa) in [
        (5u8, None),
        (5, Some(2u8)),
        (5, Some(5)),
        (4, None),
        (3, None),
        (2, None),
    ] {
        let tick_size =
            f64::from(mantissa.unwrap_or(1)) * pow10(integer_digits - f64::from(n_sig_figs));
        let decimals = if tick_size >= 1.0 {
            0.0
        } else {
            (-tick_size.log10().floor()).max(0.0)
        };
        if decimals > 100.0 {
            return Vec::new();
        }
        let decimals = decimals as u32;
        options.push(PriceGrouping {
            n_sig_figs,
            mantissa,
            tick_size,
            decimals,
            label: tick_label(tick_size, decimals),
            key: price_grouping_key(Some((n_sig_figs, mantissa))),
        });
    }
    options.sort_by(|a, b| {
        (a.tick_size - b.tick_size)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    options
}

/// `getPriceGroupingKey`: `"5:2"`, `"4:default"`, `"default:default"`.
pub fn price_grouping_key(selection: Option<(u8, Option<u8>)>) -> String {
    match selection {
        None => "default:default".into(),
        Some((n_sig_figs, mantissa)) => format!(
            "{n_sig_figs}:{}",
            mantissa.map_or_else(|| "default".into(), |m| m.to_string())
        ),
    }
}

fn tick_label(tick_size: f64, decimals: u32) -> String {
    if decimals == 0 {
        return js_number_string(tick_size.trunc());
    }
    let fixed = js_number_to_fixed(tick_size, decimals);
    let trimmed = fixed.trim_end_matches('0');
    trimmed.strip_suffix('.').unwrap_or(trimmed).into()
}

/// `10 ** exponent` for an integral exponent, as V8 evaluates it.
fn pow10(exponent: f64) -> f64 {
    10f64.powf(exponent)
}

/// The three cells of a book row and its depth bar.
#[derive(Debug, Clone, PartialEq)]
pub struct BookRowText {
    pub depth_pct: f64,
    pub price: String,
    pub size: String,
    pub total: String,
}

/// `orderbook-row.tsx`. `show_in_quote` shows size and total as `× price` with 2 decimals.
pub fn book_row_text(
    locale: Locale,
    level: &BookLevel,
    max_total: f64,
    price_decimals: u8,
    sz_decimals: u8,
    show_in_quote: bool,
) -> BookRowText {
    let (size, total, decimals) = if show_in_quote {
        (level.size * level.price, level.total * level.price, 2)
    } else {
        (level.size, level.total, sz_decimals)
    };
    let compact = NumberOpts {
        decimals: Some(decimals),
        compact: Some(true),
        ..NumberOpts::default()
    };
    BookRowText {
        depth_pct: depth_pct(level.total, max_total),
        price: display::format_number(
            locale,
            level.price.into(),
            NumberOpts::decimals(price_decimals),
        ),
        size: display::format_number(locale, size.into(), compact),
        total: display::format_number(locale, total.into(), compact),
    }
}

/// The spread line under the asks: `1.00 (0.002%)`, the server spread against the mark price.
pub fn spread_text(locale: Locale, spread: Option<&str>, mark_px: Option<&str>) -> String {
    let spread_pct = display::get_percent(NumInput::from(spread), NumInput::from(mark_px));
    format!(
        "{} ({}%)",
        display::format_number(locale, spread.into(), NumberOpts::decimals(2)),
        display::format_number(locale, spread_pct.into(), NumberOpts::decimals(3)),
    )
}
