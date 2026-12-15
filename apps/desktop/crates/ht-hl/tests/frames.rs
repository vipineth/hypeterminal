//! Every recorded mainnet frame decodes, and the typed form carries every field it had.
//! Re-record with `cargo run -p ht-hl --example capture_frames`.

use ht_hl::ws::types::{ServerFrame, WsData, parse_frame};
use serde_json::Value;

fn fixture_lines(channel: &str) -> Vec<String> {
    let path = format!(
        "{}/tests/fixtures/{channel}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path}: {error}"))
        .lines()
        .map(str::to_owned)
        .collect();
    assert!(!lines.is_empty(), "{path} is empty");
    lines
}

fn original_data(line: &str) -> Value {
    serde_json::from_str::<Value>(line).unwrap()["data"].clone()
}

fn typed_data(data: &WsData) -> Value {
    match data {
        WsData::AllMids(value) => serde_json::to_value(value),
        WsData::L2Book(value) => serde_json::to_value(value),
        WsData::Trades(value) => serde_json::to_value(value),
        WsData::Candle(value) => serde_json::to_value(value),
        WsData::ActiveAssetCtx(value) => serde_json::to_value(value),
        WsData::ActiveSpotAssetCtx(value) => serde_json::to_value(value),
        WsData::AllDexsAssetCtxs(value) => serde_json::to_value(value),
        WsData::SpotAssetCtxs(value) => serde_json::to_value(value),
        WsData::Bbo(value) => serde_json::to_value(value),
        WsData::User(_) => unreachable!("account frames are checked in user_frames.rs"),
    }
    .unwrap()
}

#[test]
fn recorded_data_frames_round_trip_through_the_typed_form() {
    for channel in [
        "allMids",
        "l2Book",
        "trades",
        "candle",
        "activeAssetCtx",
        "activeSpotAssetCtx",
        "allDexsAssetCtxs",
        "spotAssetCtxs",
        "bbo",
    ] {
        for line in fixture_lines(channel) {
            let ServerFrame::Data(data) = parse_frame(&line).unwrap() else {
                panic!("{channel} decoded as something else: {line}")
            };
            assert_eq!(data.channel(), channel);
            assert_eq!(
                typed_data(&data),
                original_data(&line),
                "{channel} lost or changed a field"
            );
        }
    }
}

#[test]
fn recorded_envelope_frames_decode() {
    for line in fixture_lines("subscriptionResponse") {
        let ServerFrame::SubscriptionResponse(response) = parse_frame(&line).unwrap() else {
            panic!("{line}")
        };
        assert_eq!(response.method, "subscribe");
        assert_eq!(response.subscription, original_data(&line)["subscription"]);
    }
    for line in fixture_lines("pong") {
        assert_eq!(parse_frame(&line).unwrap(), ServerFrame::Pong);
    }
    for line in fixture_lines("error") {
        let ServerFrame::Error(message) = parse_frame(&line).unwrap() else {
            panic!("{line}")
        };
        assert_eq!(Value::String(message), original_data(&line));
    }
}

#[test]
fn unmodeled_channels_are_reported_not_rejected() {
    let frame = parse_frame(r#"{"channel":"userTwapSliceFills","data":{}}"#).unwrap();
    assert_eq!(
        frame,
        ServerFrame::Other {
            channel: "userTwapSliceFills".into()
        }
    );
}

#[test]
fn a_data_channel_without_data_is_an_error() {
    assert!(parse_frame(r#"{"channel":"l2Book"}"#).is_err());
}
