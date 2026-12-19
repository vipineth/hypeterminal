//! Records raw mainnet websocket frames into `tests/fixtures/<channel>.jsonl`.
//!
//! `cargo run -p ht-hl --example capture_frames`

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use ht_hl::Network;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

const FRAMES_PER_CHANNEL: [(&str, usize); 12] = [
    ("allMids", 2),
    ("activeAssetCtx", 3),
    ("activeSpotAssetCtx", 3),
    ("allDexsAssetCtxs", 1),
    ("spotAssetCtxs", 1),
    ("bbo", 5),
    ("l2Book", 5),
    ("trades", 5),
    ("candle", 3),
    ("subscriptionResponse", 9),
    ("pong", 1),
    ("error", 1),
];

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let (mut socket, _) = tokio_tungstenite::connect_async(Network::Mainnet.ws_url())
        .await
        .expect("connect to mainnet");
    let subscriptions = [
        json!({ "type": "allMids" }),
        json!({ "type": "l2Book", "coin": "BTC", "nSigFigs": null, "mantissa": null }),
        json!({ "type": "trades", "coin": "BTC" }),
        json!({ "type": "candle", "coin": "BTC", "interval": "1m" }),
        json!({ "type": "activeAssetCtx", "coin": "BTC" }),
        // HYPE/USDC: spot contexts subscribe by `@<ctxIndex>` and arrive as `activeSpotAssetCtx`.
        json!({ "type": "activeAssetCtx", "coin": "@107" }),
        json!({ "type": "allDexsAssetCtxs" }),
        json!({ "type": "spotAssetCtxs" }),
        json!({ "type": "bbo", "coin": "BTC" }),
        json!({ "type": "candle", "coin": "BTC", "interval": "not-an-interval" }),
    ];
    for subscription in subscriptions {
        let frame = json!({ "method": "subscribe", "subscription": subscription });
        socket.send(Message::text(frame.to_string())).await.unwrap();
    }
    socket
        .send(Message::text(r#"{"method":"ping"}"#))
        .await
        .unwrap();

    let limits = BTreeMap::from(FRAMES_PER_CHANNEL);
    let mut captured: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let deadline = tokio::time::sleep(Duration::from_secs(60));
    tokio::pin!(deadline);
    while limits
        .iter()
        .any(|(channel, limit)| captured.get(channel).map_or(0, Vec::len) < *limit)
    {
        let message = tokio::select! {
            message = socket.next() => message.expect("socket stays open").unwrap(),
            _ = &mut deadline => break,
        };
        let Message::Text(text) = message else {
            continue;
        };
        let channel = serde_json::from_str::<Value>(&text).unwrap()["channel"]
            .as_str()
            .unwrap()
            .to_owned();
        let Some((name, limit)) = limits.get_key_value(channel.as_str()) else {
            continue;
        };
        let lines = captured.entry(name).or_default();
        if lines.len() < *limit {
            lines.push(text.to_string());
        }
    }

    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    std::fs::create_dir_all(dir).unwrap();
    for (channel, limit) in FRAMES_PER_CHANNEL {
        let lines = captured.get(channel).map(Vec::as_slice).unwrap_or_default();
        println!("{channel}: {}/{limit}", lines.len());
        if !lines.is_empty() {
            std::fs::write(format!("{dir}/{channel}.jsonl"), lines.join("\n") + "\n").unwrap();
        }
    }
}
