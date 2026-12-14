//! Parity with the web app: `fixtures/vectors/order-plan.json` is `buildOrderPlan`,
//! `buildTwapPlan` and `describePlanLegs` run over an intent grid on mainnet markets, plus the
//! body `@nktkas/hyperliquid` signed for every plan that builds
//! (`scripts/gen-vectors-orders.ts`). `order-ticket.json` covers the ticket's size and
//! price helpers and `order-validation.json` the SDK's verdict on boundary inputs.

use std::path::{Path, PathBuf};

use ht_core::market::{Market, MarketModel, MetaPayloads, parse_markets};
use ht_core::order_format::{Side, TpSl};
use ht_core::order_plan::{
    AttachedTpSl, LegRole, LimitClose, LimitEntry, MarketClose, MarketEntry, OrderIntent,
    OrderType, PLAN_ID_BYTES, PercentInput, Plan, PlanError, PlanId, PositionTpSl, ScaleEntry,
    SizeMode, SpotBalance, Swap, TriggerEntry, TwapEntry, build_plan, default_builder,
    market_price, order_price, size_for_mode_toggle, size_for_percent, size_from_input,
    validate_l1_action, validate_user_action,
};
use ht_core::signing::{
    Address, Chain, L1Action, PrivateKey, Tif, UserAction, UserSignedAction, action_hash,
    sign_l1_action, sign_user_signed_action,
};
use serde_json::{Value, json};

fn desktop() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(path: &Path) -> Value {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn vectors(file: &str) -> Value {
    read_json(&desktop().join("fixtures/vectors").join(file))
}

fn model(fixtures: &Value) -> MarketModel {
    let repo = desktop().join("../..");
    let path = |key: &str| repo.join(fixtures[key].as_str().unwrap());
    let mut payloads: MetaPayloads = serde_json::from_value(read_json(&path("meta"))).unwrap();
    payloads.outcome_meta = Some(serde_json::from_value(read_json(&path("outcomeMeta"))).unwrap());
    parse_markets(&payloads)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

/// Numbers the generator wrote as `null`, a JSON number or `"NaN"`/`"Infinity"`/`"-Infinity"`.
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

fn side(value: &Value) -> Side {
    match value.as_str().unwrap() {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        other => panic!("unknown side {other}"),
    }
}

fn buy_side(is_buy: bool) -> Side {
    if is_buy { Side::Buy } else { Side::Sell }
}

fn tif(value: &Value) -> Tif {
    serde_json::from_value(value.clone()).unwrap()
}

fn optional_text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// The web's flat entry form, mapped onto the variant its `orderType` selects.
fn entry_intent(intent: &Value) -> OrderIntent {
    let side = side(&intent["side"]);
    let size = text(&intent["sizeValue"]);
    let tp_sl =
        (flag(&intent["tpSlEnabled"]) && flag(&intent["canUseTpSl"])).then(|| AttachedTpSl {
            tp_price: text(&intent["tpPriceInput"]),
            sl_price: text(&intent["slPriceInput"]),
        });
    let order_type = intent["orderType"].as_str().unwrap();
    let trigger = |tpsl, limit_price| {
        OrderIntent::Trigger(TriggerEntry {
            side,
            size: size.clone(),
            tpsl,
            trigger_price: text(&intent["triggerPriceInput"]),
            limit_price,
        })
    };
    let limit_price = || Some(text(&intent["limitPriceInput"]));
    if !matches!(order_type, "market" | "limit") {
        assert!(
            tp_sl.is_none(),
            "{order_type} never carries TP/SL on the web"
        );
    }
    match order_type {
        "market" => OrderIntent::Market(MarketEntry {
            side,
            size,
            mark_px: text(&intent["markPx"]),
            slippage_bps: number(&intent["slippageBps"]).unwrap(),
            reduce_only: flag(&intent["reduceOnly"]),
            tp_sl,
        }),
        "limit" => OrderIntent::Limit(LimitEntry {
            side,
            size,
            price: text(&intent["limitPriceInput"]),
            tif: tif(&intent["tif"]),
            reduce_only: flag(&intent["reduceOnly"]),
            tp_sl,
        }),
        "stopMarket" => trigger(TpSl::Sl, None),
        "stopLimit" => trigger(TpSl::Sl, limit_price()),
        "takeProfitMarket" => trigger(TpSl::Tp, None),
        "takeProfitLimit" => trigger(TpSl::Tp, limit_price()),
        "scale" => OrderIntent::Scale(ScaleEntry {
            side,
            size,
            start_price: text(&intent["scaleStartPriceInput"]),
            end_price: text(&intent["scaleEndPriceInput"]),
            levels: number(&intent["scaleLevelsNum"]),
            tif: tif(&intent["tif"]),
            reduce_only: flag(&intent["reduceOnly"]),
        }),
        other => panic!("unknown order type {other}"),
    }
}

fn market_close(intent: &Value) -> MarketClose {
    MarketClose {
        size: text(&intent["size"]),
        is_long: flag(&intent["isLong"]),
        mark_px: text(&intent["markPx"]),
        slippage_bps: number(&intent["slippageBps"]).unwrap(),
    }
}

fn intent(intent: &Value) -> OrderIntent {
    match intent["kind"].as_str().unwrap() {
        "entry" => entry_intent(intent),
        "marketClose" => OrderIntent::MarketClose(market_close(intent)),
        "reverse" => OrderIntent::Reverse(market_close(intent)),
        "limitClose" => OrderIntent::LimitClose(LimitClose {
            size: text(&intent["size"]),
            is_long: flag(&intent["isLong"]),
            price: text(&intent["price"]),
        }),
        "swap" => OrderIntent::Swap(Swap {
            side: buy_side(flag(&intent["isBuy"])),
            size: text(&intent["sizeValue"]),
            mark_px: text(&intent["markPx"]),
            slippage_bps: number(&intent["slippageBps"]).unwrap(),
        }),
        "positionTpsl" => OrderIntent::PositionTpSl(PositionTpSl {
            is_long: flag(&intent["isLong"]),
            tp_price: optional_text(&intent["tpPriceInput"]),
            sl_price: optional_text(&intent["slPriceInput"]),
        }),
        other => panic!("unknown intent kind {other}"),
    }
}

fn twap_intent(intent: &Value) -> OrderIntent {
    OrderIntent::Twap(TwapEntry {
        side: side(&intent["side"]),
        size: text(&intent["sizeValue"]),
        mark_px: text(&intent["markPx"]),
        reduce_only: flag(&intent["reduceOnly"]),
        minutes: number(&intent["minutes"]),
        randomize: flag(&intent["randomize"]),
    })
}

/// How the web reports the same failure: an `ORDER_PLAN_ERRORS` key, or the big.js error it
/// throws instead.
fn error_json(error: PlanError) -> Value {
    match error {
        PlanError::InvalidPrice => json!({ "error": "invalidPrice" }),
        PlanError::InvalidSize => json!({ "error": "invalidSize" }),
        PlanError::BelowMinNotional => json!({ "error": "belowMinNotional" }),
        PlanError::BelowOutcomeMinNotional => json!({ "error": "belowOutcomeMinNotional" }),
        PlanError::NoTpSl => json!({ "error": "noTpSl" }),
        PlanError::InvalidNumber => json!({ "throws": "[big.js] Invalid number" }),
        PlanError::DivisionByZero => json!({ "throws": "[big.js] Division by zero" }),
        other => json!({ "rust": format!("{other:?}") }),
    }
}

fn role(role: LegRole) -> &'static str {
    match role {
        LegRole::Entry => "entry",
        LegRole::TakeProfit => "takeProfit",
        LegRole::StopLoss => "stopLoss",
        LegRole::Order => "order",
        LegRole::ScaleLeg => "scaleLeg",
    }
}

fn chain(value: &Value) -> Chain {
    match value.as_str().unwrap() {
        "mainnet" => Chain::Mainnet,
        "testnet" => Chain::Testnet,
        other => panic!("unknown chain {other}"),
    }
}

fn hex(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

fn plan_id(value: &Value) -> PlanId {
    let bytes: [u8; PLAN_ID_BYTES] = hex::decode(value.as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    PlanId::from_bytes(bytes)
}

/// Collects every difference so one run shows them all.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    fn expect(&mut self, name: &str, what: &str, actual: impl Into<Value>, expected: &Value) {
        let actual = actual.into();
        if &actual != expected {
            self.0.push(format!(
                "{name}: {what}\n  rust: {actual}\n  web:  {expected}"
            ));
        }
    }

    fn assert_none(self, group: &str, total: usize) {
        let shown = &self.0[..self.0.len().min(10)];
        assert!(
            self.0.is_empty(),
            "{} of {total} {group} vectors differ:\n{}",
            self.0.len(),
            shown.join("\n")
        );
    }
}

/// The signed request for a plan that built: same action hash and body as the SDK's.
fn check_signed(
    failures: &mut Failures,
    name: &str,
    case: &Value,
    action: &L1Action,
    key: &PrivateKey,
) {
    let signed = &case["signed"];
    let nonce = signed["nonce"].as_u64().unwrap();
    let expires_after = signed["expiresAfter"].as_u64();
    if let Err(error) = validate_l1_action(action, nonce, expires_after) {
        failures
            .0
            .push(format!("{name}: the SDK signed what Rust refuses: {error}"));
    }
    let hash = action_hash(action, nonce, None, expires_after);
    failures.expect(name, "action hash", hex(&hash), &signed["actionHash"]);
    let request = sign_l1_action(
        key,
        action,
        nonce,
        chain(&signed["chain"]),
        None,
        expires_after,
    );
    failures.expect(name, "body", request.body, &signed["body"]);
}

fn markets_by_name<'a>(model: &'a MarketModel, vectors: &Value) -> Vec<(String, &'a Market)> {
    vectors["markets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let name = text(&entry["name"]);
            let market = model
                .market(&name)
                .unwrap_or_else(|| panic!("no market {name}"));
            (name, market)
        })
        .collect()
}

#[test]
fn order_plans_match_the_web() {
    let vectors = vectors("order-plan.json");
    let model = model(&vectors["fixtures"]);
    let markets = markets_by_name(&model, &vectors);
    let market = |name: &str| {
        markets
            .iter()
            .find(|(market, _)| market == name)
            .map(|(_, market)| *market)
            .unwrap()
    };
    let key = PrivateKey::from_hex(vectors["key"].as_str().unwrap()).unwrap();
    let cases = vectors["plans"].as_array().unwrap();
    assert!(cases.len() >= 3000, "only {} plan vectors", cases.len());
    let mut failures = Failures::default();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let plan = build_plan(
            market(case["market"].as_str().unwrap()),
            &intent(&case["intent"]),
        );
        let plan = match plan {
            Ok(Plan::Orders(plan)) => plan,
            Ok(Plan::Twap(_)) => panic!("{name}: an order intent built a TWAP"),
            Err(error) => {
                failures.expect(name, "result", error_json(error), &case["result"]);
                continue;
            }
        };
        let result = json!({
            "orders": serde_json::to_value(&plan.orders).unwrap(),
            "grouping": serde_json::to_value(plan.grouping).unwrap(),
        });
        failures.expect(name, "plan", result, &case["result"]);
        let legs: Vec<Value> = plan
            .legs()
            .into_iter()
            .map(|leg| json!({ "role": role(leg.role), "price": leg.price.as_str() }))
            .collect();
        failures.expect(name, "legs", legs, &case["legs"]);
        let builder = flag(&case["builder"]).then(default_builder);
        let action = plan.into_action(&plan_id(&case["planId"]), builder);
        check_signed(&mut failures, name, case, &action, &key);
    }
    failures.assert_none("order plan", cases.len());
}

#[test]
fn twap_plans_match_the_web() {
    let vectors = vectors("order-plan.json");
    let model = model(&vectors["fixtures"]);
    let key = PrivateKey::from_hex(vectors["key"].as_str().unwrap()).unwrap();
    let cases = vectors["twaps"].as_array().unwrap();
    assert!(cases.len() >= 300, "only {} twap vectors", cases.len());
    let mut failures = Failures::default();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let market = model.market(case["market"].as_str().unwrap()).unwrap();
        match build_plan(market, &twap_intent(&case["intent"])) {
            Ok(plan @ Plan::Twap(_)) => {
                let Plan::Twap(twap) = &plan else {
                    unreachable!()
                };
                let result = json!({ "twap": serde_json::to_value(twap).unwrap() });
                failures.expect(name, "plan", result, &case["result"]);
                let action = plan.into_action(&PlanId::from_bytes([0; PLAN_ID_BYTES]), None);
                check_signed(&mut failures, name, case, &action, &key);
            }
            Ok(Plan::Orders(_)) => panic!("{name}: a TWAP built orders"),
            Err(error) => failures.expect(name, "result", error_json(error), &case["result"]),
        }
    }
    failures.assert_none("twap", cases.len());
}

#[test]
fn default_builder_is_the_web_config() {
    let vectors = vectors("order-plan.json");
    let config = &vectors["defaultBuilder"];
    let builder = default_builder();
    assert_eq!(
        builder.builder,
        Address::parse(config["b"].as_str().unwrap()).unwrap()
    );
    assert_eq!(Some(u64::from(builder.fee)), config["f"].as_u64());
}

fn mode(value: &Value) -> SizeMode {
    match value.as_str().unwrap() {
        "base" => SizeMode::Base,
        "quote" => SizeMode::Quote,
        other => panic!("unknown size mode {other}"),
    }
}

fn size_result(result: Result<String, PlanError>) -> Value {
    match result {
        Ok(out) => json!({ "ok": out }),
        Err(error) => error_json(error),
    }
}

/// `{ input, ok | throws }` from the generator, without the input.
fn expected(case: &Value) -> Value {
    let mut case = case.as_object().unwrap().clone();
    case.remove("input");
    Value::Object(case)
}

#[test]
fn size_inputs_match_the_web() {
    let vectors = vectors("order-ticket.json");
    let mut failures = Failures::default();
    let from_input = vectors["sizeFromInput"].as_array().unwrap();
    for case in from_input {
        let input = &case["input"];
        let actual = size_from_input(
            input["sizeInput"].as_str().unwrap(),
            mode(&input["sizeMode"]),
            number(&input["price"]).unwrap(),
            input["szDecimals"].as_u64().unwrap() as u32,
        );
        failures.expect(
            &input.to_string(),
            "getSizeFromInput",
            size_result(actual),
            &expected(case),
        );
    }
    let for_percent = vectors["sizeForPercent"].as_array().unwrap();
    for case in for_percent {
        let input = &case["input"];
        let balance = &input["spotBalance"];
        let actual = size_for_percent(&PercentInput {
            pct: number(&input["pct"]).unwrap(),
            is_spot: flag(&input["isSpotMarket"]),
            side: side(&input["side"]),
            mode: mode(&input["sizeMode"]),
            price: number(&input["price"]).unwrap(),
            max_size: number(&input["maxSize"]).unwrap(),
            spot_balance: SpotBalance {
                base_available: number(&balance["baseAvailable"]).unwrap(),
                quote_available: number(&balance["quoteAvailable"]).unwrap(),
            },
            sz_decimals: input["szDecimals"].as_u64().unwrap() as u32,
        });
        failures.expect(
            &input.to_string(),
            "getSizeForPercent",
            size_result(actual),
            &expected(case),
        );
    }
    let toggle = vectors["sizeForModeToggle"].as_array().unwrap();
    for case in toggle {
        let input = &case["input"];
        let actual = size_for_mode_toggle(
            number(&input["sizeValue"]).unwrap(),
            mode(&input["sizeMode"]),
            number(&input["price"]).unwrap(),
            input["szDecimals"].as_u64().unwrap() as u32,
        );
        failures.expect(
            &input.to_string(),
            "getSizeValueForModeToggle",
            size_result(actual),
            &expected(case),
        );
    }
    let total = from_input.len() + for_percent.len() + toggle.len();
    assert!(total >= 1000);
    failures.assert_none("size input", total);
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

/// A double the way the generator writes one: integral values as JSON integers like
/// `JSON.stringify`, the infinities as strings.
fn double_json(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9e15 {
        json!(value as i64)
    } else if value.is_finite() {
        json!(value)
    } else if value > 0.0 {
        json!("Infinity")
    } else {
        json!("-Infinity")
    }
}

#[test]
fn ticket_prices_match_the_web() {
    let vectors = vectors("order-ticket.json");
    let mut failures = Failures::default();
    let order_prices = vectors["orderPrice"].as_array().unwrap();
    for case in order_prices {
        let input = &case["input"];
        let field = |key: &str| input[key].as_str().unwrap();
        let actual = order_price(
            order_type(&input["orderType"]),
            number(&input["markPx"]).unwrap(),
            field("limitPriceInput"),
            field("triggerPriceInput"),
            field("scaleStartPriceInput"),
            field("scaleEndPriceInput"),
        )
        .map(|price| json!({ "ok": double_json(price) }))
        .unwrap_or_else(error_json);
        failures.expect(&input.to_string(), "getOrderPrice", actual, &expected(case));
    }
    let market_prices = vectors["marketPrice"].as_array().unwrap();
    for case in market_prices {
        let input = &case["input"];
        let actual = market_price(
            side(&input["side"]),
            input["markPx"].as_str().unwrap(),
            number(&input["slippageBps"]).unwrap(),
        );
        failures.expect(
            &input.to_string(),
            "getMarketPrice",
            size_result(actual),
            &expected(case),
        );
    }
    assert!(order_prices.len() >= 300 && market_prices.len() >= 100);
    failures.assert_none("ticket price", order_prices.len() + market_prices.len());
}

/// `{"type": …, …params}`, the object the SDK validates before signing.
fn tagged(case: &Value) -> Value {
    let mut action = case["params"].as_object().unwrap().clone();
    action.insert("type".into(), case["type"].clone());
    Value::Object(action)
}

/// The SDK checks `expiresAfter` outside the action, so its issue carries no path.
fn sdk_path(error_path: &str) -> &str {
    if error_path == "expiresAfter" {
        ""
    } else {
        error_path
    }
}

#[test]
fn validation_matches_the_sdk() {
    let vectors = vectors("order-validation.json");
    let key = PrivateKey::from_hex(vectors["key"].as_str().unwrap()).unwrap();
    let mut failures = Failures::default();
    let l1 = vectors["l1"].as_array().unwrap();
    for case in l1 {
        let name = format!("{} {}", case["type"], case["params"]);
        let action: L1Action =
            serde_json::from_value(tagged(case)).unwrap_or_else(|err| panic!("{name}: {err}"));
        let nonce = case["nonce"].as_u64().unwrap();
        let expires_after = case["expiresAfter"].as_u64();
        match validate_l1_action(&action, nonce, expires_after) {
            Ok(()) => {
                failures.expect(&name, "accepted", true, &case["accepted"]);
                if case["accepted"] == true {
                    let request =
                        sign_l1_action(&key, &action, nonce, Chain::Testnet, None, expires_after);
                    failures.expect(&name, "body", request.body, &case["body"]);
                }
            }
            Err(error) => {
                failures.expect(&name, "accepted", false, &case["accepted"]);
                failures.expect(&name, "path", sdk_path(error.path()), &case["path"]);
            }
        }
    }
    let user = vectors["userSigned"].as_array().unwrap();
    for case in user {
        let name = format!("{} {}", case["type"], case["params"]);
        let payload: UserAction =
            serde_json::from_value(tagged(case)).unwrap_or_else(|err| panic!("{name}: {err}"));
        let chain_id = vectors["signatureChainId"].as_str().unwrap();
        let action = UserSignedAction {
            chain: Chain::Mainnet,
            signature_chain_id: u64::from_str_radix(&chain_id[2..], 16).unwrap(),
            nonce: case["nonce"].as_u64().unwrap(),
            action: payload,
        };
        match validate_user_action(&action) {
            Ok(()) => {
                failures.expect(&name, "accepted", true, &case["accepted"]);
                if case["accepted"] == true {
                    let request = sign_user_signed_action(&key, &action);
                    failures.expect(&name, "body", request.body, &case["body"]);
                }
            }
            Err(error) => {
                failures.expect(&name, "accepted", false, &case["accepted"]);
                failures.expect(&name, "path", error.path(), &case["path"]);
            }
        }
    }
    assert!(l1.iter().any(|case| case["accepted"] == false));
    failures.assert_none("validation", l1.len() + user.len());
}
