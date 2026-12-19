//! Display strings for derived numbers. API prices are shown as sent.

use ht_core::display::{self, Locale, NumberOpts, PriceOpts};

pub const EMPTY: &str = "-";

/// The web's `formatPrice(markPx, { decimals: priceDecimals })`: `$97,123`.
pub fn price(mark_px: Option<&str>, price_decimals: u32) -> String {
    let opts = PriceOpts {
        number: NumberOpts::decimals(price_decimals.try_into().unwrap_or(u8::MAX)),
        trim_zeros: None,
    };
    display::format_price(Locale::EnUs, mark_px.into(), opts)
}

/// `+1.23%` from percentage points.
pub fn change(points: Option<f64>) -> String {
    points.map_or(EMPTY.into(), |p| format!("{p:+.2}%"))
}

/// `$1.23B`, `$45.6M`, `$7.89K`, `$12.34`.
pub fn usd_compact(value: Option<f64>) -> String {
    let Some(value) = value else {
        return EMPTY.into();
    };
    let (scaled, suffix) = [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")]
        .into_iter()
        .find(|(unit, _)| value.abs() >= *unit)
        .map_or((value, ""), |(unit, suffix)| (value / unit, suffix));
    format!("${scaled:.2}{suffix}")
}

/// Hourly funding as a percent with four decimals and a sign, like the web's selector.
pub fn funding(rate: Option<&str>) -> String {
    match rate.and_then(|rate| rate.parse::<f64>().ok()) {
        Some(0.0) => "0.0000%".into(),
        Some(rate) => format!("{:+.4}%", rate * 100.0),
        None => EMPTY.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_derived_numbers() {
        assert_eq!(change(Some(1.234)), "+1.23%");
        assert_eq!(change(Some(-0.5)), "-0.50%");
        assert_eq!(change(None), "-");
        assert_eq!(usd_compact(Some(1_234_000_000.0)), "$1.23B");
        assert_eq!(usd_compact(Some(45_600_000.0)), "$45.60M");
        assert_eq!(usd_compact(Some(12.345)), "$12.35");
        assert_eq!(funding(Some("0.0000125")), "+0.0013%");
        assert_eq!(funding(Some("-0.0001")), "-0.0100%");
        assert_eq!(funding(Some("0.0")), "0.0000%");
        assert_eq!(funding(None), "-");
        assert_eq!(price(Some("97123.5"), 1), "$97,123.5");
        assert_eq!(price(Some("3000.10"), 2), "$3,000.1");
        assert_eq!(price(None, 2), "-");
    }
}
