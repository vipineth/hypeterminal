//! Parity with the web app: `fixtures/vectors/order-{price,size}.json` are `formatPriceForOrder`,
//! `formatTriggerPxForOrder` and `formatSizeForOrder` run by `scripts/gen-vectors.sh` over an
//! input grid. Every case must match.

use std::path::Path;

use ht_core::market::MarketKind;
use ht_core::order_format::{
    OrderFormatError, PriceRounding, PricedMarket, Side, TpSl, format_price_for_order,
    format_size_for_order, format_trigger_px_for_order,
};
use serde_json::{Value, json};

fn vectors(file: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/vectors")
        .join(file);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let vectors: Value = serde_json::from_str(&text).unwrap();
    vectors["groups"].as_array().unwrap().clone()
}

fn market(value: &Value) -> PricedMarket {
    let kind = match value["kind"].as_str().unwrap() {
        "perp" => MarketKind::Perp,
        "builderPerp" => MarketKind::BuilderPerp,
        "spot" => MarketKind::Spot,
        "outcome" => MarketKind::Outcome,
        other => panic!("unknown kind {other}"),
    };
    PricedMarket {
        kind,
        sz_decimals: value["szDecimals"].as_u64().unwrap() as u32,
    }
}

fn side(value: &Value) -> Side {
    match value.as_str().unwrap() {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        other => panic!("unknown side {other}"),
    }
}

fn result_json(result: Result<String, OrderFormatError>) -> Value {
    match result {
        Ok(out) => json!({ "out": out }),
        Err(OrderFormatError::InvalidPrice) => json!({ "error": "invalidPrice" }),
        Err(OrderFormatError::InvalidSize) => json!({ "error": "invalidSize" }),
        Err(OrderFormatError::OutOfRange) => json!({ "error": "outOfRange" }),
    }
}

/// Runs every case of every group through `format` and compares with the TS outcome.
fn check(file: &str, format: impl Fn(&Value, &str) -> Result<String, OrderFormatError>) {
    let mut equal = 0;
    for group in vectors(file) {
        for case in group["cases"].as_array().unwrap() {
            // TS also takes null; Rust takes text, where "" is the same invalid input.
            let input = case["in"].as_str().unwrap_or("");
            let expected = json!({ "out": case.get("out"), "error": case.get("error") });
            let expected: Value = expected
                .as_object()
                .unwrap()
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let actual = result_json(format(&group, input));
            assert_eq!(
                actual, expected,
                "{file} {} {} {} {}{} input {input:?}",
                group["fn"], group["market"], group["side"], group["rounding"], group["tpsl"]
            );
            equal += 1;
        }
    }
    assert!(equal > 1_000, "{file}: only {equal} cases");
    println!("{file}: {equal} cases equal");
}

#[test]
fn order_prices_match_typescript() {
    check("order-price.json", |group, input| {
        let (market, side) = (market(&group["market"]), side(&group["side"]));
        let price = match group["fn"].as_str().unwrap() {
            "formatPriceForOrder" => {
                let rounding = match group["rounding"].as_str().unwrap() {
                    "passive" => PriceRounding::Passive,
                    _ => PriceRounding::Aggressive,
                };
                format_price_for_order(input, market, side, rounding)
            }
            "formatTriggerPxForOrder" => {
                let tpsl = if group["tpsl"] == "tp" {
                    TpSl::Tp
                } else {
                    TpSl::Sl
                };
                format_trigger_px_for_order(input, market, side, tpsl)
            }
            other => panic!("unknown fn {other}"),
        };
        price.map(|price| price.to_string())
    });
}

#[test]
fn order_sizes_match_typescript() {
    check("order-size.json", |group, input| {
        format_size_for_order(input, market(&group["market"]).sz_decimals)
            .map(|size| size.to_string())
    });
}
