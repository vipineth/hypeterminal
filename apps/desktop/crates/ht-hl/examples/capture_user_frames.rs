//! Records one account's raw mainnet websocket frames, the set the web's account views subscribe
//! to, and prints each channel's frame count, largest frame and longest quiet gap.
//!
//! `cargo run -p ht-hl --example capture_user_frames -- <address> [seconds] [--write[=a,b]]`
//!
//! `--write` saves up to `FRAMES_PER_CHANNEL` frames of each channel to
//! `tests/fixtures/user/<channel>.jsonl`; `--write=twapStates,userHistoricalOrders` saves only
//! those channels, leaving the other recordings alone. Read-only: it only subscribes.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use ht_hl::Network;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

const FRAMES_PER_CHANNEL: usize = 2;

#[derive(Default)]
struct Stats {
    frames: Vec<String>,
    count: usize,
    max_bytes: usize,
    last: Option<Instant>,
    max_gap: Duration,
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let user = args
        .first()
        .expect("usage: capture_user_frames <address> [seconds] [--write]")
        .to_lowercase();
    let seconds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(60);
    // `None`: no writing. An empty list: every channel.
    let write: Option<Vec<String>> = args.iter().find_map(|arg| {
        let rest = arg.strip_prefix("--write")?;
        match rest.strip_prefix('=') {
            Some(list) => Some(list.split(',').map(str::to_owned).collect()),
            None => rest.is_empty().then(Vec::new),
        }
    });

    let (mut socket, _) = tokio_tungstenite::connect_async(Network::Mainnet.ws_url())
        .await
        .expect("connect to mainnet");
    let subscriptions = [
        json!({ "type": "webData3", "user": user }),
        json!({ "type": "allDexsClearinghouseState", "user": user }),
        json!({ "type": "spotState", "user": user }),
        json!({ "type": "openOrders", "user": user, "dex": "ALL_DEXS" }),
        json!({ "type": "twapStates", "user": user, "dex": "ALL_DEXS" }),
        json!({ "type": "userFills", "user": user, "aggregateByTime": true }),
        json!({ "type": "userFundings", "user": user }),
        json!({ "type": "userHistoricalOrders", "user": user }),
    ];
    for subscription in subscriptions {
        let frame = json!({ "method": "subscribe", "subscription": subscription });
        socket.send(Message::text(frame.to_string())).await.unwrap();
    }

    let start = Instant::now();
    let mut stats: BTreeMap<String, Stats> = BTreeMap::new();
    let deadline = tokio::time::sleep(Duration::from_secs(seconds));
    tokio::pin!(deadline);
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    loop {
        let message = tokio::select! {
            message = socket.next() => message.expect("socket stays open").unwrap(),
            _ = ping.tick() => {
                socket.send(Message::text(r#"{"method":"ping"}"#)).await.unwrap();
                continue;
            }
            _ = &mut deadline => break,
        };
        let Message::Text(text) = message else {
            continue;
        };
        let channel = serde_json::from_str::<Value>(&text).unwrap()["channel"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if channel == "pong" || channel == "subscriptionResponse" {
            continue;
        }
        let now = Instant::now();
        let entry = stats.entry(channel).or_default();
        entry.count += 1;
        entry.max_bytes = entry.max_bytes.max(text.len());
        let gap = now - entry.last.unwrap_or(start);
        entry.max_gap = entry.max_gap.max(gap);
        entry.last = Some(now);
        if entry.frames.len() < FRAMES_PER_CHANNEL {
            entry.frames.push(text.to_string());
        }
    }

    let end = Instant::now();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/user");
    if write.is_some() {
        std::fs::create_dir_all(dir).unwrap();
    }
    for (channel, entry) in &stats {
        let tail = end - entry.last.unwrap_or(start);
        println!(
            "{channel}: {} frames, largest {} bytes, longest gap {:.1} s (then {:.1} s quiet)",
            entry.count,
            entry.max_bytes,
            entry.max_gap.as_secs_f64(),
            tail.as_secs_f64()
        );
        if write
            .as_ref()
            .is_some_and(|only| only.is_empty() || only.contains(channel))
        {
            std::fs::write(
                format!("{dir}/{channel}.jsonl"),
                entry.frames.join("\n") + "\n",
            )
            .unwrap();
        }
    }
}
