//! Read-only mainnet checks. Run with `cargo test -- --ignored live_`.

use ht_hl::Network;
use ht_hl::info::{InfoClient, InfoRequest};
use serde_json::Value;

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
