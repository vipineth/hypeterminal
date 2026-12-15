//! Read-only mainnet checks. Run with `cargo test -- --ignored live_`.

use std::time::Duration;

use ht_hl::Network;
use ht_hl::info::{InfoClient, InfoRequest};
use ht_hl::ws::{ConnectionState, WsClient};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::time::timeout;

fn universe_names(meta: &Value) -> Vec<&str> {
    meta["universe"]
        .as_array()
        .unwrap()
        .iter()
        .map(|asset| asset["name"].as_str().unwrap())
        .collect()
}

#[tokio::test]
#[ignore]
async fn live_info_meta_decodes() {
    let meta: Value = InfoClient::new(Network::Mainnet)
        .request(&InfoRequest::Meta { dex: None })
        .await
        .unwrap();
    assert!(universe_names(&meta).contains(&"BTC"));
}

#[tokio::test]
#[ignore]
async fn live_info_meta_and_asset_ctxs_decodes() {
    let (meta, ctxs): (Value, Vec<Value>) = InfoClient::new(Network::Mainnet)
        .request(&InfoRequest::MetaAndAssetCtxs { dex: None })
        .await
        .unwrap();
    let names = universe_names(&meta);
    assert_eq!(names.len(), ctxs.len());
    let btc = &ctxs[names.iter().position(|name| *name == "BTC").unwrap()];
    assert!(btc["markPx"].is_string(), "markPx stays a string: {btc}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_ws_l2_book_btc_updates_within_5s() {
    let client = WsClient::new(&Handle::current(), Network::Mainnet);
    let mut book = client.l2_book("BTC", None, None);
    let update = timeout(Duration::from_secs(5), book.recv())
        .await
        .expect("an l2Book update within 5 s")
        .unwrap();
    assert_eq!(update.coin, "BTC");
    assert!(!update.levels[0].is_empty() && !update.levels[1].is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_ws_active_asset_ctx_btc_delivers_3_frames_within_5s() {
    let client = WsClient::new(&Handle::current(), Network::Mainnet);
    let mut feed = client.active_asset_ctx("BTC");
    let frames = timeout(Duration::from_secs(5), async {
        let mut frames = Vec::new();
        while frames.len() < 3 {
            frames.push(feed.recv().await.unwrap());
        }
        frames
    })
    .await
    .expect("3 activeAssetCtx frames within 5 s");
    assert!(frames.iter().all(|frame| frame.coin == "BTC"));
    assert!(frames[2].ctx.mark_px.parse::<f64>().unwrap() > 0.0);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_ws_spot_and_builder_contexts_echo_their_coin() {
    let client = WsClient::new(&Handle::current(), Network::Mainnet);
    let mut purr = client.active_spot_asset_ctx("PURR/USDC");
    let mut hype = client.active_spot_asset_ctx("@107");
    let mut dexs = client.all_dexs_asset_ctxs();
    let wait = Duration::from_secs(5);
    let purr = timeout(wait, purr.recv())
        .await
        .expect("PURR/USDC")
        .unwrap();
    assert_eq!(purr.coin, "PURR/USDC");
    let hype = timeout(wait, hype.recv()).await.expect("@107").unwrap();
    assert_eq!(hype.coin, "@107");
    let dexs = timeout(wait, dexs.recv())
        .await
        .expect("allDexsAssetCtxs")
        .unwrap();
    let builder = dexs
        .ctxs
        .iter()
        .find(|(dex, _)| dex == "xyz")
        .expect("xyz dex");
    let coin = "xyz:XYZ100".to_owned();
    assert!(!builder.1.is_empty());
    let mut xyz = client.active_asset_ctx(&coin);
    let xyz = timeout(wait, xyz.recv())
        .await
        .expect("xyz:XYZ100")
        .unwrap();
    assert_eq!(xyz.coin, coin);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_ws_reconnect_resubscribes() {
    let client = WsClient::new(&Handle::current(), Network::Mainnet);
    let mut state = client.watch_state();
    let mut book = client.l2_book("BTC", None, None);
    let before = timeout(Duration::from_secs(5), book.recv())
        .await
        .unwrap()
        .unwrap();

    client.reconnect();
    timeout(
        Duration::from_secs(5),
        state.wait_for(|s| matches!(s, ConnectionState::Backoff { .. })),
    )
    .await
    .expect("socket dropped")
    .unwrap();
    while book.try_recv().is_some() {}
    timeout(
        Duration::from_secs(10),
        state.wait_for(|s| *s == ConnectionState::Open),
    )
    .await
    .expect("socket reopened")
    .unwrap();

    let after = timeout(Duration::from_secs(5), book.recv())
        .await
        .expect("a book on the new socket")
        .unwrap();
    assert_eq!(after.coin, "BTC");
    assert!(after.time >= before.time);
}
