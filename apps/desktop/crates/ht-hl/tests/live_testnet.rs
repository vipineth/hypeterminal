//! Testnet only, with the operator's testnet account. Run with `cargo test -- --ignored live_`;
//! `scripts/verify.sh --live` points `HT_TESTNET_ENV_FILE` at the web app's `.env.local`.
//! Keys and addresses from that file are never printed: asserts carry fixed messages.

use std::collections::HashMap;

use ht_core::signing::{Address, L1Action, PrivateKey};
use ht_hl::Network;
use ht_hl::agents::agent_grant;
use ht_hl::exchange::{ExchangeClient, ExchangeError, ExchangeResponse};
use ht_hl::info::InfoClient;

/// `KEY=value` lines. A missing file fails the run: a live tier that skips proves nothing.
fn testnet_env() -> HashMap<String, String> {
    let path = std::env::var("HT_TESTNET_ENV_FILE")
        .expect("HT_TESTNET_ENV_FILE is not set (scripts/verify.sh --live sets it)");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("cannot read the testnet env file at HT_TESTNET_ENV_FILE"));
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn var<'a>(env: &'a HashMap<String, String>, name: &str) -> &'a str {
    env.get(name)
        .unwrap_or_else(|| panic!("{name} is missing from the testnet env file"))
}

/// The parse error would echo the value, so it is dropped.
fn address(env: &HashMap<String, String>, name: &str) -> Address {
    Address::parse(var(env, name))
        .ok()
        .unwrap_or_else(|| panic!("{name} is not an address"))
}

#[tokio::test]
#[ignore]
async fn live_testnet_agent_is_approved() {
    let env = testnet_env();
    let account = address(&env, "HL_TESTNET_PRINCIPAL_ADDRESS");
    let agent = address(&env, "HL_TESTNET_AGENT_ADDRESS");
    let key = PrivateKey::from_hex(var(&env, "HL_TESTNET_AGENT_KEY")).expect("agent key parses");
    assert!(
        key.address() == agent,
        "the agent key does not match the agent address"
    );

    let grant = agent_grant(&InfoClient::new(Network::Testnet), account, agent)
        .await
        .unwrap_or_else(|_| panic!("testnet info did not answer"));
    let grant = grant.expect("the testnet agent is not approved for the principal");
    assert!(
        grant.name.is_some(),
        "the testnet agent is listed by extraAgents with a name"
    );

    let stranger = Address::from_bytes([0x12; 20]);
    let none = agent_grant(&InfoClient::new(Network::Testnet), account, stranger)
        .await
        .unwrap_or_else(|_| panic!("testnet info did not answer"));
    assert!(
        none.is_none(),
        "a random address must not count as an agent"
    );
}

#[tokio::test]
#[ignore]
async fn live_testnet_signed_noop() {
    let env = testnet_env();
    let key = PrivateKey::from_hex(var(&env, "HL_TESTNET_AGENT_KEY")).expect("agent key parses");
    let reply = ExchangeClient::new(Network::Testnet)
        .send_l1(&key, &L1Action::Noop)
        .await;
    // Hyperliquid's rejection text names the signer, so only the kind of failure is shown.
    let outcome = match &reply {
        Ok(ExchangeResponse::Default) => "ok",
        Ok(_) => "an unexpected response type",
        Err(ExchangeError::Rejected(_)) => "rejected by the exchange",
        Err(ExchangeError::Status { .. }) => "an HTTP error",
        Err(ExchangeError::Transport(_)) => "a transport error",
        Err(ExchangeError::Decode(_)) => "an undecodable reply",
        Err(ExchangeError::MainnetRefused) => "a mainnet refusal",
        Err(ExchangeError::Invalid(_)) => "an invalid action",
    };
    assert!(
        outcome == "ok",
        "testnet did not accept the agent's noop: {outcome}"
    );
}
