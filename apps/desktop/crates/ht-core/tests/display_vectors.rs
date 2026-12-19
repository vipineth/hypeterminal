//! Parity with the web app: `fixtures/vectors/display.json` is `lib/format.ts` (en-US) and
//! `domain/market/calculations.ts` run by `scripts/gen-vectors.sh` over an input grid. Where the
//! web throws (Intl `RangeError`), Rust returns the fallback `-`.

use std::path::Path;

use ht_core::display::{
    FALLBACK, Locale, NumInput, NumberOpts, PriceOpts, SignDisplay, TokenOpts, format_number,
    format_percent, format_price, format_token, format_usd, get_24h_change, get_avg_price,
    get_oi_usd, get_percent, shorten_address,
};
use serde_json::Value;

fn vectors(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/vectors")
        .join(file);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// A JS number string (`String(x)`, `"-0"`) as an `f64`.
fn js_num(text: &str) -> f64 {
    text.parse()
        .unwrap_or_else(|_| panic!("not a JS number: {text}"))
}

fn same(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits(),
        (None, None) => true,
        _ => false,
    }
}

fn input(value: &Value) -> NumInput<'_> {
    if let Some(num) = value.get("num") {
        NumInput::Num(js_num(num.as_str().unwrap()))
    } else if let Some(text) = value.get("str") {
        NumInput::Str(text.as_str().unwrap())
    } else {
        NumInput::Missing
    }
}

fn decimals(value: Option<&Value>) -> Option<u8> {
    value
        .and_then(Value::as_u64)
        .map(|d| u8::try_from(d).unwrap())
}

/// The web's `opts` argument: a number means decimals, a string means symbol, else an object.
fn number_opts(opts: &Value) -> NumberOpts {
    if opts.is_number() {
        return NumberOpts::decimals(decimals(Some(opts)).unwrap());
    }
    NumberOpts {
        decimals: decimals(opts.get("decimals")),
        compact: opts.get("compact").and_then(Value::as_bool),
        min_fraction_digits: decimals(opts.get("minimumFractionDigits")),
        max_fraction_digits: decimals(opts.get("maximumFractionDigits")),
        sign_display: opts
            .get("signDisplay")
            .map(|sign| match sign.as_str().unwrap() {
                "auto" => SignDisplay::Auto,
                "exceptZero" => SignDisplay::ExceptZero,
                other => panic!("unported signDisplay {other}"),
            }),
    }
}

fn expected(case: &Value) -> &str {
    match case.get("out") {
        Some(out) => out.as_str().unwrap(),
        None => {
            assert_eq!(case["error"], "RangeError", "{case}");
            FALLBACK
        }
    }
}

#[test]
fn formatters_match_web() {
    let vectors = vectors("display.json");
    assert_eq!(vectors["locale"], "en-US");
    let mut checked = 0;
    let mut failures = Vec::new();
    for group in vectors["formatters"].as_array().unwrap() {
        let fn_name = group["fn"].as_str().unwrap();
        let opts = &group["opts"];
        for case in group["cases"].as_array().unwrap() {
            let value = input(&case["in"]);
            let actual = match fn_name {
                "formatNumber" => format_number(Locale::EnUs, value, number_opts(opts)),
                "formatUSD" => format_usd(Locale::EnUs, value, number_opts(opts)),
                "formatPercent" => format_percent(Locale::EnUs, value, number_opts(opts)),
                "formatPrice" => format_price(
                    Locale::EnUs,
                    value,
                    PriceOpts {
                        number: number_opts(opts),
                        trim_zeros: opts.get("trimZeros").and_then(Value::as_bool),
                    },
                ),
                "formatToken" => {
                    let token = if let Some(symbol) = opts.as_str() {
                        TokenOpts {
                            symbol: Some(symbol),
                            ..TokenOpts::default()
                        }
                    } else {
                        TokenOpts {
                            number: number_opts(opts),
                            symbol: opts.get("symbol").and_then(Value::as_str),
                        }
                    };
                    format_token(Locale::EnUs, value, token)
                }
                other => panic!("unknown formatter {other}"),
            };
            checked += 1;
            if actual != expected(case) {
                failures.push(format!(
                    "{fn_name}({}, {opts}): web {:?}, rust {actual:?}",
                    case["in"],
                    expected(case)
                ));
            }
        }
    }
    assert!(checked > 2000, "only {checked} cases");
    assert!(
        failures.is_empty(),
        "{} of {checked} differ:\n{}",
        failures.len(),
        failures[..failures.len().min(40)].join("\n")
    );
}

#[test]
fn shorten_address_matches_web() {
    let vectors = vectors("display.json");
    for case in vectors["shortenAddress"].as_array().unwrap() {
        let start = case["start"].as_u64().map_or(4, |n| n as usize);
        let end = case["end"].as_u64().map_or(4, |n| n as usize);
        assert_eq!(
            shorten_address(case["address"].as_str().unwrap(), start, end),
            case["out"].as_str().unwrap(),
            "{case}"
        );
    }
}

#[test]
fn calculations_match_web() {
    let vectors = vectors("display.json");
    let mut checked = 0;
    let mut failures = Vec::new();
    for group in vectors["calculations"].as_array().unwrap() {
        let fn_name = group["fn"].as_str().unwrap();
        for case in group["cases"].as_array().unwrap() {
            let (a, b) = (input(&case["a"]), input(&case["b"]));
            let actual = match fn_name {
                "getPercent" => Some(get_percent(a, b)),
                "getAvgPrice" => get_avg_price(a, b),
                "get24hChange" => get_24h_change(a, b),
                "getOiUsd" => get_oi_usd(a, b),
                other => panic!("unknown calculation {other}"),
            };
            assert!(case.get("error").is_none(), "web threw: {case}");
            let web = case["out"].as_str().map(js_num);
            checked += 1;
            if !same(actual, web) {
                failures.push(format!("{fn_name}{case}: rust {actual:?}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {checked} differ:\n{}",
        failures.len(),
        failures[..failures.len().min(40)].join("\n")
    );
}
