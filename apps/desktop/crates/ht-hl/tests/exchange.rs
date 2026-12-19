//! The exchange client and the agent check against a local fake of the API. No network.

use std::time::{SystemTime, UNIX_EPOCH};

use ht_core::order_plan::ActionError;
use ht_core::signing::{
    Address, Chain, L1Action, PrivateKey, Signature, UpdateLeverageAction, action_hash, l1_digest,
    recover_address,
};
use ht_hl::Network;
use ht_hl::agents::{AgentGrant, agent_grant};
use ht_hl::exchange::{ExchangeClient, ExchangeError, ExchangeResponse};
use ht_hl::info::InfoClient;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

// Hardhat's first dev account: a key the whole internet knows. Test use only.
const DEV_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const ACCOUNT: &str = "0x00000000000000000000000000000000000000aa";

/// Answers one request per reply, in order, and reports each request's path and JSON body.
async fn serve(replies: Vec<Value>) -> (String, mpsc::UnboundedReceiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head_end, length) = loop {
                let n = socket.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                    break (pos + 4, length);
                }
            };
            while buf.len() < head_end + length {
                let n = socket.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&buf[..head_end]);
            let path = head.split(' ').nth(1).unwrap().to_owned();
            let body = serde_json::from_slice(&buf[head_end..head_end + length]).unwrap();
            let reply = reply.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            tx.send((path, body)).ok();
        }
    });
    (base_url, rx)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn bytes32(value: &Value) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    hex::decode_to_slice(&value.as_str().unwrap()[2..], &mut bytes).unwrap();
    bytes
}

#[tokio::test]
async fn a_testnet_action_is_signed_by_the_agent_and_its_reply_typed() {
    let (base_url, mut received) = serve(vec![
        json!({"status": "ok", "response": {"type": "default"}}),
    ])
    .await;
    let client = ExchangeClient::with_base_url(Network::Testnet, &base_url);
    let key = PrivateKey::from_hex(DEV_KEY).unwrap();

    let before = now_ms();
    let reply = client.send_l1(&key, &L1Action::Noop).await.unwrap();
    assert_eq!(reply, ExchangeResponse::Default);

    let (path, body) = received.recv().await.unwrap();
    assert_eq!(path, "/exchange");
    assert_eq!(body["action"], json!({"type": "noop"}));
    let nonce = body["nonce"].as_u64().unwrap();
    assert!(nonce >= before && nonce <= now_ms());
    let signature = Signature {
        r: bytes32(&body["signature"]["r"]),
        s: bytes32(&body["signature"]["s"]),
        v: body["signature"]["v"].as_u64().unwrap() as u8,
    };
    let digest = l1_digest(
        &action_hash(&L1Action::Noop, nonce, None, None),
        Chain::Testnet,
    );
    assert_eq!(recover_address(&digest, &signature).unwrap(), key.address());
}

#[tokio::test]
async fn back_to_back_actions_get_increasing_nonces() {
    let ok = json!({"status": "ok", "response": {"type": "default"}});
    let (base_url, mut received) = serve(vec![ok.clone(), ok.clone(), ok]).await;
    let client = ExchangeClient::with_base_url(Network::Testnet, &base_url);
    let key = PrivateKey::from_hex(DEV_KEY).unwrap();
    let mut nonces = Vec::new();
    for _ in 0..3 {
        client.clone().send_l1(&key, &L1Action::Noop).await.unwrap();
        nonces.push(received.recv().await.unwrap().1["nonce"].as_u64().unwrap());
    }
    assert!(nonces[0] < nonces[1] && nonces[1] < nonces[2], "{nonces:?}");
}

#[tokio::test]
async fn a_rejected_request_is_a_typed_error() {
    let (base_url, _received) = serve(vec![json!({
        "status": "err",
        "response": "User or API Wallet 0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266 does not exist."
    })])
    .await;
    let client = ExchangeClient::with_base_url(Network::Testnet, &base_url);
    let key = PrivateKey::from_hex(DEV_KEY).unwrap();
    let error = client.send_l1(&key, &L1Action::Noop).await.unwrap_err();
    assert!(
        matches!(error, ExchangeError::Rejected(message) if message.contains("does not exist"))
    );
}

#[tokio::test]
async fn mainnet_is_refused_before_any_io() {
    let key = PrivateKey::from_hex(DEV_KEY).unwrap();
    // Nothing listens on the discard port: any attempt to send would be a transport error.
    let unreachable = ExchangeClient::with_base_url(Network::Mainnet, "http://127.0.0.1:9");
    for client in [unreachable, ExchangeClient::new(Network::Mainnet)] {
        let error = client.send_l1(&key, &L1Action::Noop).await.unwrap_err();
        assert!(matches!(error, ExchangeError::MainnetRefused), "{error}");
    }
}

#[tokio::test]
async fn an_action_the_sdk_would_refuse_is_never_signed_or_sent() {
    let key = PrivateKey::from_hex(DEV_KEY).unwrap();
    let client = ExchangeClient::with_base_url(Network::Testnet, "http://127.0.0.1:9");
    let leverage = L1Action::UpdateLeverage(UpdateLeverageAction {
        asset: 0,
        is_cross: true,
        leverage: 0,
    });
    let error = client.send_l1(&key, &leverage).await.unwrap_err();
    assert!(
        matches!(error, ExchangeError::Invalid(ActionError::LeverageBelowOne)),
        "{error}"
    );
}

#[tokio::test]
async fn a_named_agent_is_found_in_extra_agents() {
    let agent = PrivateKey::from_hex(DEV_KEY).unwrap().address();
    let (base_url, mut received) = serve(vec![json!([
        {"name": "other", "address": "0x00000000000000000000000000000000000000bb", "validUntil": null},
        {"name": "HT Mobile", "address": agent.to_string().to_uppercase().replace("0X", "0x"), "validUntil": 1802329178256u64},
    ])])
    .await;
    let account = Address::parse(ACCOUNT).unwrap();
    let grant = agent_grant(&InfoClient::with_base_url(&base_url), account, agent)
        .await
        .unwrap();
    assert_eq!(
        grant,
        Some(AgentGrant {
            name: Some("HT Mobile".into()),
            valid_until: Some(1802329178256)
        })
    );
    let (path, body) = received.recv().await.unwrap();
    assert_eq!(path, "/info");
    assert_eq!(body, json!({"type": "extraAgents", "user": ACCOUNT}));
}

#[tokio::test]
async fn an_unnamed_agent_is_found_by_its_role_and_a_stranger_is_not() {
    let agent = PrivateKey::from_hex(DEV_KEY).unwrap().address();
    let account = Address::parse(ACCOUNT).unwrap();
    let (base_url, mut received) = serve(vec![
        json!([]),
        json!({"role": "agent", "data": {"user": ACCOUNT}}),
        json!([]),
        json!({"role": "missing"}),
    ])
    .await;
    let info = InfoClient::with_base_url(&base_url);
    let unnamed = agent_grant(&info, account, agent).await.unwrap();
    assert_eq!(
        unnamed,
        Some(AgentGrant {
            name: None,
            valid_until: None
        })
    );
    received.recv().await.unwrap();
    let (_, role_request) = received.recv().await.unwrap();
    assert_eq!(
        role_request,
        json!({"type": "userRole", "user": agent.to_string()})
    );
    assert_eq!(agent_grant(&info, account, agent).await.unwrap(), None);
}
