//! Parity with big.js: `fixtures/vectors/account-big.json` is big.js 7 and the web app's
//! `toBig`/`toSafeBig` run by `scripts/gen-vectors.sh` over an input grid.

use std::path::Path;

use ht_core::account::big::{Big, Rounding, js_math_round, js_number_string, js_number_to_fixed};
use serde_json::{Value, json};

fn vectors() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vectors/account-big.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn big(text: &str) -> Big {
    Big::parse(text).unwrap_or_else(|_| panic!("{text:?} is not a big.js number"))
}

fn rounding(rm: &Value) -> Rounding {
    match rm.as_u64().unwrap() {
        0 => Rounding::Down,
        1 => Rounding::HalfUp,
        2 => Rounding::HalfEven,
        3 => Rounding::Up,
        other => panic!("rounding mode {other}"),
    }
}

#[test]
fn big_matches_big_js() {
    let vectors = vectors();
    let mut equal = 0;

    for case in vectors["pairs"].as_array().unwrap() {
        let (x, y) = (
            big(case["x"].as_str().unwrap()),
            big(case["y"].as_str().unwrap()),
        );
        let label = format!("{} op {}", case["x"], case["y"]);
        assert_eq!(json!(x.plus(&y).to_fixed()), case["plus"], "{label} plus");
        assert_eq!(
            json!(x.minus(&y).to_fixed()),
            case["minus"],
            "{label} minus"
        );
        assert_eq!(
            json!(x.times(&y).to_fixed()),
            case["times"],
            "{label} times"
        );
        let div = match x.div(&y) {
            Some(q) => json!({ "ok": q.to_fixed() }),
            None => json!({ "throws": true }),
        };
        assert_eq!(div, case["div"], "{label} div");
        let cmp = x.cmp(&y) as i8;
        assert_eq!(json!(cmp), case["cmp"], "{label} cmp");
        equal += 5;
    }

    for case in vectors["unary"].as_array().unwrap() {
        let x = big(case["x"].as_str().unwrap());
        let label = case["x"].to_string();
        assert_eq!(json!(x.to_fixed()), case["toFixed"], "{label} toFixed");
        assert_eq!(
            json!(x.to_js_string()),
            case["toString"],
            "{label} toString"
        );
        assert_eq!(
            x.to_number(),
            case["toNumber"].as_f64().unwrap(),
            "{label} toNumber"
        );
        assert_eq!(json!(x.abs().to_fixed()), case["abs"], "{label} abs");
        for fixed in case["fixed"].as_array().unwrap() {
            let dp = fixed["dp"].as_u64().unwrap() as u32;
            assert_eq!(
                json!(x.to_fixed_dp(dp)),
                fixed["out"],
                "{label} toFixed({dp})"
            );
            equal += 1;
        }
        for round in case["round"].as_array().unwrap() {
            let dp = round["dp"].as_i64().unwrap();
            let out = x.round(dp, rounding(&round["rm"])).to_fixed();
            assert_eq!(
                json!(out),
                round["out"],
                "{label} round({dp}, {})",
                round["rm"]
            );
            equal += 1;
        }
        equal += 4;
    }

    for case in vectors["numbers"].as_array().unwrap() {
        let mut n = case["n"].as_f64().unwrap();
        if case["negativeZero"] == true {
            n = -0.0;
        }
        let label = case["string"].to_string();
        assert_eq!(
            json!(Big::from_f64(n).unwrap().to_fixed()),
            case["big"],
            "Big({label})"
        );
        assert_eq!(
            json!(js_number_string(n)),
            case["string"],
            "String({label})"
        );
        assert_eq!(
            json!(js_number_to_fixed(n, 1)),
            case["fixed1"],
            "{label}.toFixed(1)"
        );
        assert_eq!(
            json!(js_number_to_fixed(n, 2)),
            case["fixed2"],
            "{label}.toFixed(2)"
        );
        assert_eq!(
            js_math_round(n),
            case["round"].as_f64().unwrap(),
            "Math.round({label})"
        );
        equal += 5;
    }

    for case in vectors["toBig"].as_array().unwrap() {
        let text = case["in"].as_str().unwrap();
        let to_big = Big::to_big(text).map(|value| value.to_fixed());
        assert_eq!(json!(to_big), case["toBig"], "toBig({text:?})");
        assert_eq!(
            json!(Big::safe(text).to_fixed()),
            case["toSafeBig"],
            "toSafeBig({text:?})"
        );
        equal += 2;
    }

    assert!(equal > 5_000, "only {equal} values compared");
    println!("account-big vectors: {equal} values equal");
}
