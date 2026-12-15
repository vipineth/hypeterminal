//! Parity with the web app: `fixtures/vectors/order-form.json` is `validatePerpOrder` and
//! `validateSpotOrder` run over a grid of ticket states, plus the `order-types.ts` predicates
//! and labels (`scripts/gen-vectors-form.ts`).

use std::path::Path;

use ht_core::order_form::{
    BaseOrderInput, FormValidation, OrderFields, PerpOrderFields, SpotOrderFields, validate_order,
};
use ht_core::order_format::Side;
use ht_core::order_plan::OrderType;
use serde_json::Value;

fn vectors() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vectors/order-form.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

/// A JSON number, `null`, or the generator's `"NaN"`/`"Infinity"`/`"-Infinity"`.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Null => None,
        Value::Number(number) => number.as_f64(),
        Value::String(text) => Some(match text.as_str() {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            other => panic!("not a number: {other}"),
        }),
        other => panic!("not a number: {other}"),
    }
}

fn num(value: &Value) -> f64 {
    number(value).expect("non-null number")
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn order_type(value: &Value) -> OrderType {
    match value.as_str().unwrap() {
        "market" => OrderType::Market,
        "limit" => OrderType::Limit,
        "stopMarket" => OrderType::StopMarket,
        "stopLimit" => OrderType::StopLimit,
        "takeProfitMarket" => OrderType::TakeProfitMarket,
        "takeProfitLimit" => OrderType::TakeProfitLimit,
        "twap" => OrderType::Twap,
        "scale" => OrderType::Scale,
        other => panic!("unknown order type {other}"),
    }
}

fn base(input: &Value) -> BaseOrderInput {
    BaseOrderInput {
        is_connected: flag(&input["isConnected"]),
        is_wallet_loading: flag(&input["isWalletLoading"]),
        available_balance: num(&input["availableBalance"]),
        collateral_pending: flag(&input["collateralPending"]),
        has_market: flag(&input["hasMarket"]),
        has_asset_index: flag(&input["hasAssetIndex"]),
        needs_agent_approval: flag(&input["needsAgentApproval"]),
        is_ready_to_trade: flag(&input["isReadyToTrade"]),
        price: num(&input["price"]),
        size_value: num(&input["sizeValue"]),
        order_value: num(&input["orderValue"]),
        side: match input["side"].as_str().unwrap() {
            "buy" => Side::Buy,
            "sell" => Side::Sell,
            other => panic!("unknown side {other}"),
        },
        uses_limit_price: flag(&input["usesLimitPrice"]),
    }
}

fn perp(input: &Value) -> OrderFields {
    OrderFields::Perp(PerpOrderFields {
        order_type: order_type(&input["orderType"]),
        is_delisted: flag(&input["isDelisted"]),
        mark_px: num(&input["markPx"]),
        max_size: num(&input["maxSize"]),
        uses_trigger_price: flag(&input["usesTriggerPrice"]),
        trigger_price_num: number(&input["triggerPriceNum"]),
        trigger_price_input: text(&input["triggerPriceInput"]),
        stop_order: flag(&input["stopOrder"]),
        scale_order: flag(&input["scaleOrder"]),
        twap_order: flag(&input["twapOrder"]),
        scale_start_price_num: number(&input["scaleStartPriceNum"]),
        scale_end_price_num: number(&input["scaleEndPriceNum"]),
        scale_levels_num: number(&input["scaleLevelsNum"]),
        twap_minutes_num: number(&input["twapMinutesNum"]),
        tp_sl_enabled: flag(&input["tpSlEnabled"]),
        can_use_tp_sl: flag(&input["canUseTpSl"]),
        tp_price_input: text(&input["tpPriceInput"]),
        sl_price_input: text(&input["slPriceInput"]),
        limit_price_input: text(&input["limitPriceInput"]),
        live_mark_px: input["liveMarkPx"].as_str().map(str::to_owned),
        sz_decimals: u32::try_from(input["szDecimals"].as_u64().unwrap()).unwrap(),
    })
}

fn spot(input: &Value) -> OrderFields {
    OrderFields::Spot(SpotOrderFields {
        base_available: num(&input["baseAvailable"]),
        quote_available: num(&input["quoteAvailable"]),
        base_token: text(&input["baseToken"]),
        quote_token: text(&input["quoteToken"]),
    })
}

fn assert_case(case: &Value, got: &FormValidation) {
    let name = case["name"].as_str().unwrap();
    if let Some(thrown) = case.get("throws") {
        // The TS throws out of the render; the port fails closed instead.
        assert!(
            !got.valid() && !got.can_submit && !got.errors.is_empty(),
            "{name}: TS threw {thrown}, port gave {got:?}"
        );
        return;
    }
    let out = &case["out"];
    let errors: Vec<(String, String)> = out["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (text(&e["id"]), text(&e["message"])))
        .collect();
    let got_errors: Vec<(String, String)> = got
        .errors
        .iter()
        .map(|e| (e.id.to_owned(), e.message.clone()))
        .collect();
    assert_eq!(got_errors, errors, "{name}: errors");
    assert_eq!(got.valid(), flag(&out["valid"]), "{name}: valid");
    assert_eq!(got.can_submit, flag(&out["canSubmit"]), "{name}: canSubmit");
    assert_eq!(
        got.needs_approval,
        flag(&out["needsApproval"]),
        "{name}: needsApproval"
    );
}

#[test]
fn perp_validation_matches_the_web() {
    let vectors = vectors();
    let cases = vectors["perp"].as_array().unwrap();
    assert!(cases.len() > 1000);
    for case in cases {
        let input = &case["input"];
        assert_case(case, &validate_order(&base(input), &perp(input)));
    }
}

#[test]
fn spot_validation_matches_the_web() {
    let vectors = vectors();
    let cases = vectors["spot"].as_array().unwrap();
    assert!(cases.len() > 50);
    for case in cases {
        let input = &case["input"];
        assert_case(case, &validate_order(&base(input), &spot(input)));
    }
}

#[test]
fn order_type_predicates_match_the_web() {
    let vectors = vectors();
    let rows = vectors["orderTypes"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let t = order_type(&row["orderType"]);
        let expect = |key: &str| flag(&row[key]);
        assert_eq!(t.is_stop(), expect("isStop"), "{t:?} isStop");
        assert_eq!(t.is_take_profit(), expect("isTakeProfit"), "{t:?}");
        assert_eq!(t.is_trigger(), expect("isTrigger"), "{t:?}");
        assert_eq!(t.is_scale(), expect("isScale"), "{t:?}");
        assert_eq!(t.is_twap(), expect("isTwap"), "{t:?}");
        assert_eq!(t.uses_limit_price(), expect("usesLimitPrice"), "{t:?}");
        assert_eq!(t.uses_trigger_price(), expect("usesTriggerPrice"), "{t:?}");
        assert_eq!(t.can_use_tp_sl(), expect("canUseTpSl"), "{t:?}");
        assert_eq!(t.is_taker(), expect("isTaker"), "{t:?}");
        assert_eq!(
            t.is_market_execution(),
            expect("isMarketExecution"),
            "{t:?}"
        );
        assert_eq!(t.advanced_label(), row["label"].as_str(), "{t:?} label");
    }
}
