//! Parity with the web app: `fixtures/vectors/market-model.json` is `parseMarkets` run by
//! `scripts/gen-vectors.sh` over the shared fixtures. Every market, token, question, issue and
//! coin lookup must match.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ht_core::market::{Market, MarketModel, MetaPayloads, parse_markets};
use serde_json::{Map, Value, json};

fn desktop() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(path: &Path) -> Value {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn payloads(input: &Value) -> MetaPayloads {
    if let Some(payloads) = input.get("payloads") {
        return serde_json::from_value(payloads.clone()).unwrap();
    }
    let fixtures = &input["fixtures"];
    let repo = desktop().join("../..");
    let mut payloads: MetaPayloads =
        serde_json::from_value(read_json(&repo.join(fixtures["meta"].as_str().unwrap()))).unwrap();
    if fixtures["withoutSpot"] == true {
        payloads.spot_meta = None;
    }
    payloads.outcome_meta = fixtures["outcomeMeta"]
        .as_str()
        .map(|path| serde_json::from_value(read_json(&repo.join(path))).unwrap());
    payloads
}

/// The TS model's JSON shape: derived fields the Rust types compute instead of store.
fn market_json(market: &Market) -> Value {
    let mut value = serde_json::to_value(market).unwrap();
    let object = value.as_object_mut().unwrap();
    object.insert("priceDecimals".into(), json!(market.price_decimals()));
    object.insert("szDecimals".into(), json!(market.sz_decimals()));
    object.insert("isDelisted".into(), json!(market.is_delisted()));
    if let Some(perp) = market.perp() {
        object.insert("crossAllowed".into(), json!(perp.cross_allowed()));
    }
    value
}

fn model_json(model: &MarketModel, lookups: &[Value]) -> Map<String, Value> {
    let indices: BTreeSet<u32> = model.tokens().iter().map(|token| token.index).collect();
    let names: BTreeSet<&str> = model
        .tokens()
        .iter()
        .map(|token| token.name.as_str())
        .collect();
    let token_by_index = indices
        .into_iter()
        .map(|index| json!({ "index": index, "name": model.token(index).unwrap().name }))
        .collect();
    let token_by_name = names
        .into_iter()
        .map(|name| json!({ "name": name, "index": model.token_named(name).unwrap().index }))
        .collect();
    let lookups = lookups
		.iter()
		.map(|lookup| {
			let coin = lookup["coin"].as_str().unwrap();
			json!({ "coin": coin, "assetId": model.coin_asset_id(coin), "decimals": model.coin_decimals(coin) })
		})
		.collect();
    let entries = [
        (
            "markets",
            Value::Array(model.markets().iter().map(market_json).collect()),
        ),
        (
            "listed",
            Value::Array(model.listed().map(|market| json!(market.name())).collect()),
        ),
        ("dexes", serde_json::to_value(model.dexes()).unwrap()),
        ("tokens", serde_json::to_value(model.tokens()).unwrap()),
        ("tokenByIndex", Value::Array(token_by_index)),
        ("tokenByName", Value::Array(token_by_name)),
        (
            "questions",
            serde_json::to_value(model.questions().values().collect::<Vec<_>>()).unwrap(),
        ),
        ("issues", serde_json::to_value(model.issues()).unwrap()),
        ("lookups", Value::Array(lookups)),
    ];
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), normalize(value)))
        .collect()
}

/// `null` and a missing key mean the same; JSON numbers compare by value (`1` equals `1.0`).
fn normalize(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, normalize(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
        Value::Number(n) => json!(n.as_f64().unwrap()),
        other => other,
    }
}

fn sort_by_key(items: &mut Value, key: &str) {
    items
        .as_array_mut()
        .unwrap()
        .sort_by(|a, b| a[key].to_string().cmp(&b[key].to_string()));
}

#[test]
fn market_model_matches_typescript() {
    let vectors = read_json(&desktop().join("fixtures/vectors/market-model.json"));
    let cases = vectors["cases"].as_array().unwrap();
    assert!(
        cases.len() >= 6,
        "expected every vector case, got {}",
        cases.len()
    );

    let mut compared = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let model = parse_markets(&payloads(&case["input"]));
        let expected = case["model"].as_object().unwrap();
        let mut actual = model_json(&model, expected["lookups"].as_array().unwrap());
        for (section, expected) in expected {
            let mut expected = normalize(expected.clone());
            let actual = actual
                .get_mut(section)
                .unwrap_or_else(|| panic!("{name}: no section {section}"));
            if section == "tokenByIndex" || section == "tokenByName" {
                let key = if section == "tokenByIndex" {
                    "index"
                } else {
                    "name"
                };
                sort_by_key(&mut expected, key);
                sort_by_key(actual, key);
            }
            let (expected, actual) = (expected.as_array().unwrap(), actual.as_array().unwrap());
            assert_eq!(expected.len(), actual.len(), "{name}: {section} length");
            for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
                assert_eq!(actual, expected, "{name}: {section}[{index}]");
                compared += 1;
            }
        }
    }
    assert!(compared > 10_000, "only {compared} values compared");
    println!(
        "market-model vectors: {} cases, {compared} values equal",
        cases.len()
    );
}
