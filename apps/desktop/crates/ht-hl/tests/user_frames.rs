//! Recorded mainnet account frames decode into `ht_core::wire_account`, keep every value they
//! model, and drive the account math. Re-record with
//! `cargo run -p ht-hl --example capture_user_frames -- <address> 60 --write`.

use ht_core::account::{
    AccountState, AccountStreams, Balances, build_account_state, build_tp_sl_orders_by_coin,
    get_balances, get_order_type_config, parse_account_mode,
};
use ht_hl::ws::types::{ServerFrame, WsData, parse_frame};
use ht_hl::ws::user::{UserData, fills_history, historical_orders_history};
use serde::Serialize;
use serde_json::Value;

fn frames(channel: &str) -> Vec<(Value, UserData)> {
    let path = format!(
        "{}/tests/fixtures/user/{channel}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let frames: Vec<_> = text
        .lines()
        .map(|line| {
            let ServerFrame::Data(WsData::User(data)) = parse_frame(line).unwrap() else {
                panic!("{channel} decoded as something else")
            };
            assert_eq!(data.channel(), channel);
            let original = serde_json::from_str::<Value>(line).unwrap()["data"].clone();
            (original, data)
        })
        .collect();
    assert!(!frames.is_empty(), "{path} is empty");
    frames
}

/// Every value the typed form holds is in the original, unchanged. `null` in the typed form is
/// an optional field the frame left out.
fn assert_subset(typed: &Value, original: &Value, path: &str) {
    match (typed, original) {
        (Value::Null, _) => {}
        (Value::Object(typed), Value::Object(original)) => {
            for (key, value) in typed {
                let inner = original.get(key).unwrap_or(&Value::Null);
                assert_subset(value, inner, &format!("{path}.{key}"));
            }
        }
        (Value::Array(typed), Value::Array(original)) => {
            assert_eq!(typed.len(), original.len(), "{path} length");
            for (i, (typed, original)) in typed.iter().zip(original).enumerate() {
                assert_subset(typed, original, &format!("{path}[{i}]"));
            }
        }
        _ => assert_eq!(typed, original, "{path}"),
    }
}

fn check<T: Serialize>(typed: &T, original: &Value, channel: &str) {
    assert_subset(&serde_json::to_value(typed).unwrap(), original, channel);
}

#[test]
fn every_account_frame_keeps_the_values_it_models() {
    for channel in [
        "webData3",
        "allDexsClearinghouseState",
        "spotState",
        "openOrders",
        "userFills",
        "userFundings",
        "twapStates",
        "userHistoricalOrders",
    ] {
        for (original, data) in frames(channel) {
            match &data {
                UserData::WebData3(value) => check(value, &original, channel),
                UserData::AllDexsClearinghouseState(value) => check(value, &original, channel),
                UserData::SpotState(value) => check(value, &original, channel),
                UserData::OpenOrders(value) => check(value, &original, channel),
                UserData::UserFills(value) => check(value, &original, channel),
                UserData::UserFundings(value) => check(value, &original, channel),
                UserData::TwapStates(value) => check(value, &original, channel),
                UserData::UserHistoricalOrders(value) => check(value, &original, channel),
                UserData::ActiveAssetData(value) => check(value, &original, channel),
            }
        }
    }
}

#[test]
fn recorded_ledgers_build_an_account_and_balances() {
    let (_, UserData::WebData3(web)) = &frames("webData3")[0] else {
        unreachable!()
    };
    let (_, UserData::AllDexsClearinghouseState(perp)) = &frames("allDexsClearinghouseState")[0]
    else {
        unreachable!()
    };
    let (_, UserData::SpotState(spot)) = &frames("spotState")[0] else {
        unreachable!()
    };
    let state = &web.user_state;
    let mode = parse_account_mode(state.abstraction.as_deref(), state.dex_abstraction_enabled);
    let account = AccountState::Ready(build_account_state(AccountStreams {
        user: perp.user.clone(),
        mode,
        spot_current: true,
        perp_current: true,
        clearinghouse_states: perp.clearinghouse_states.clone(),
        spot: spot.spot_state.clone(),
    }));
    let Balances::Ready {
        perp, total_usd, ..
    } = get_balances(&account, &[], false, false, None)
    else {
        panic!("a recorded account has balances")
    };
    assert_eq!(perp[0].key, "perp:");
    assert!(total_usd.parse::<f64>().unwrap() > 0.0);
}

#[test]
fn recorded_open_orders_carry_types_and_tpsl() {
    for (_, data) in frames("openOrders") {
        let UserData::OpenOrders(event) = data else {
            unreachable!()
        };
        assert_eq!(event.dex, "ALL_DEXS");
        assert!(!event.orders.is_empty());
        for order in &event.orders {
            assert!(!get_order_type_config(order).full_label.is_empty());
        }
        build_tp_sl_orders_by_coin(&event.orders);
    }
}

#[test]
fn recorded_fills_accumulate_newest_first() {
    let mut history = fills_history();
    let recorded = frames("userFills");
    for (_, data) in &recorded {
        let UserData::UserFills(event) = data else {
            unreachable!()
        };
        history.apply(event.fills.clone(), event.is_snapshot == Some(true));
    }
    let UserData::UserFills(snapshot) = &recorded[0].1 else {
        unreachable!()
    };
    assert_eq!(snapshot.is_snapshot, Some(true));
    assert!(history.items().len() > snapshot.fills.len());
    assert!(history.items().windows(2).all(|w| w[0].time >= w[1].time));
}

#[test]
fn recorded_fundings_decode_as_a_snapshot() {
    let (_, UserData::UserFundings(event)) = &frames("userFundings")[0] else {
        unreachable!()
    };
    assert_eq!(event.is_snapshot, Some(true));
    assert!(event.fundings.iter().all(|f| !f.coin.is_empty()));
}

#[test]
fn recorded_twap_states_list_running_twaps() {
    for (_, data) in frames("twapStates") {
        let UserData::TwapStates(event) = data else {
            unreachable!()
        };
        assert_eq!(event.dex, "ALL_DEXS");
        assert!(
            !event.states.is_empty(),
            "the recorded address had a TWAP running"
        );
        for (twap_id, state) in &event.states {
            assert!(*twap_id > 0);
            assert!(state.minutes >= 5 && state.minutes <= 1440);
            assert!(state.executed_sz.parse::<f64>().unwrap() <= state.sz.parse::<f64>().unwrap());
        }
    }
}

#[test]
fn recorded_order_history_keeps_one_entry_per_order_newest_first() {
    let recorded = frames("userHistoricalOrders");
    let UserData::UserHistoricalOrders(snapshot) = &recorded[0].1 else {
        unreachable!()
    };
    assert_eq!(snapshot.is_snapshot, Some(true));
    let mut history = historical_orders_history();
    for (_, data) in &recorded {
        let UserData::UserHistoricalOrders(event) = data else {
            unreachable!()
        };
        history.apply(event.order_history.clone(), event.is_snapshot == Some(true));
    }
    let items = history.items();
    assert!(!items.is_empty());
    assert!(
        items
            .windows(2)
            .all(|w| w[0].status_timestamp >= w[1].status_timestamp)
    );
    let mut oids: Vec<u64> = items.iter().map(|entry| entry.order.oid).collect();
    oids.sort_unstable();
    oids.dedup();
    assert_eq!(
        oids.len(),
        items.len(),
        "one entry per oid, as the web keys them"
    );
}
