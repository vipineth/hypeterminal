//! Parity with the web app: `fixtures/vectors/order-result.json` is `toLegState`,
//! `interpretOrderStatuses` and `reportSettlement`'s answered branch (orders and TWAPs) run over
//! every reply shape, plus lookup-built canceled legs and `getOutcomeLabel`
//! (`scripts/gen-vectors-result.ts`).

use std::path::Path;

use ht_core::order_plan::{LegRole, PlanLeg};
use ht_core::order_result::{
    LegState, OrderOutcome, OrderResult, PlacedOutcome, interpret_order_reply,
    interpret_order_statuses, interpret_twap_reply, outcome_label, to_leg_state,
};
use ht_core::signing::WireDecimal;
use serde_json::Value;

fn vectors() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vectors/order-result.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn cases<'a>(vectors: &'a Value, group: &str) -> &'a [Value] {
    let cases = vectors[group].as_array().unwrap();
    assert!(!cases.is_empty(), "{group} is empty");
    cases
}

fn legs(value: &Value) -> Vec<PlanLeg> {
    let legs = value.as_array().unwrap().iter().map(|leg| PlanLeg {
        role: match leg["role"].as_str().unwrap() {
            "entry" => LegRole::Entry,
            "takeProfit" => LegRole::TakeProfit,
            "stopLoss" => LegRole::StopLoss,
            "order" => LegRole::Order,
            "scaleLeg" => LegRole::ScaleLeg,
            other => panic!("unknown role {other}"),
        },
        price: WireDecimal::parse(leg["price"].as_str().unwrap()).unwrap(),
    });
    legs.collect()
}

fn sizes(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|size| text(size).unwrap())
        .collect()
}

fn placed_outcome(value: &Value) -> PlacedOutcome {
    match value.as_str().unwrap() {
        "filled" => PlacedOutcome::Filled,
        "resting" => PlacedOutcome::Resting,
        "triggerSet" => PlacedOutcome::TriggerSet,
        other => panic!("unknown placed outcome {other}"),
    }
}

fn order_outcome(value: &Value) -> OrderOutcome {
    match value.as_str().unwrap() {
        "filled" => OrderOutcome::Filled,
        "partiallyFilled" => OrderOutcome::PartiallyFilled,
        "resting" => OrderOutcome::Resting,
        "triggerSet" => OrderOutcome::TriggerSet,
        "twapStarted" => OrderOutcome::TwapStarted,
        other => panic!("unknown outcome {other}"),
    }
}

fn state(value: &Value) -> LegState {
    match value["status"].as_str().unwrap() {
        "placed" => LegState::Placed {
            outcome: placed_outcome(&value["outcome"]),
            filled_sz: text(&value["filledSz"]),
            avg_px: text(&value["avgPx"]),
        },
        "rejected" => LegState::Rejected {
            reason: text(&value["reason"]),
        },
        "canceled" => LegState::Canceled {
            market_settled: value["marketSettled"].as_bool().unwrap(),
        },
        "missing" => LegState::Missing,
        other => panic!("unknown leg status {other}"),
    }
}

fn states(value: &Value) -> Vec<LegState> {
    value.as_array().unwrap().iter().map(state).collect()
}

fn result(value: &Value) -> OrderResult {
    if value["ok"].as_bool().unwrap() {
        return OrderResult::Placed {
            outcome: order_outcome(&value["outcome"]),
            detail: text(&value["detail"]),
            avg_px: text(&value["avgPx"]),
        };
    }
    let error = text(&value["error"]).unwrap();
    match value["status"].as_str().unwrap() {
        "failed" => OrderResult::Failed(error),
        "canceled" => OrderResult::Canceled(error),
        "unknown" => OrderResult::Unknown(error),
        "notSent" => OrderResult::NotSent(error),
        other => panic!("unknown result status {other}"),
    }
}

#[test]
fn leg_states_match_the_web() {
    let vectors = vectors();
    for case in cases(&vectors, "toLegState") {
        assert_eq!(
            to_leg_state(&case["status"]),
            state(&case["state"]),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn order_replies_match_the_web() {
    let vectors = vectors();
    for case in cases(&vectors, "orders") {
        let name = &case["name"];
        let (legs, sizes) = (legs(&case["legs"]), sizes(&case["sizes"]));
        let read: Vec<LegState> = case["response"]["data"]["statuses"]
            .as_array()
            .unwrap()
            .iter()
            .map(to_leg_state)
            .collect();
        assert_eq!(read, states(&case["states"]), "{name}: states");
        assert_eq!(
            interpret_order_statuses(&read, &legs, &sizes),
            result(&case["statusesResult"]),
            "{name}: statuses"
        );
        assert_eq!(
            interpret_order_reply(&case["response"], &legs, &sizes),
            result(&case["replyResult"]),
            "{name}: reply"
        );
    }
    for case in cases(&vectors, "oddReplies") {
        assert_eq!(
            interpret_order_reply(
                &case["response"],
                &legs(&case["legs"]),
                &sizes(&case["sizes"])
            ),
            result(&case["result"]),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn canceled_legs_match_the_web() {
    let vectors = vectors();
    for case in cases(&vectors, "canceled") {
        assert_eq!(
            interpret_order_statuses(&states(&case["states"]), &legs(&case["legs"]), &[]),
            result(&case["result"]),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn twap_replies_match_the_web() {
    let vectors = vectors();
    for case in cases(&vectors, "twap") {
        assert_eq!(
            interpret_twap_reply(&case["response"]),
            result(&case["result"]),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn outcome_labels_match_the_web() {
    let vectors = vectors();
    for case in cases(&vectors, "outcomeLabels") {
        assert_eq!(
            outcome_label(order_outcome(&case["outcome"])),
            case["label"].as_str().unwrap()
        );
    }
}
