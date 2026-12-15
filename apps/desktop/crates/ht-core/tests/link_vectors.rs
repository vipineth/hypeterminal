//! Parity with the web app: `fixtures/vectors/link.json` is `readPhoneLink` from
//! `apps/terminal/src/lib/phone-link/link-payload.ts` over links `createPhoneLinkUrl` made, hand-built
//! payloads and broken encodings (`scripts/gen-vectors-link.ts`). Every status and field must match.

use std::path::Path;

use ht_core::link::{LinkRead, PhoneLink, read_link};
use ht_core::signing::Chain;
use serde_json::{Value, json};

fn cases() -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vectors/link.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let vectors: Value = serde_json::from_str(&text).unwrap();
    vectors["cases"].as_array().unwrap().clone()
}

fn chain_name(chain: Chain) -> &'static str {
    match chain {
        Chain::Mainnet => "Mainnet",
        Chain::Testnet => "Testnet",
    }
}

fn link_json(link: &PhoneLink) -> Value {
    json!({
        "address": link.address.to_string(),
        "agentAddress": link.agent_address.to_string(),
        "agentKey": link.agent_key.to_hex().as_str(),
        "network": chain_name(link.network),
        "validUntil": link.valid_until,
    })
}

/// The TS result's shape: `{status, link?}`.
fn result_json(read: &LinkRead) -> Value {
    match read {
        LinkRead::Ok(link) => json!({"status": "ok", "link": link_json(link)}),
        LinkRead::Expired(link) => json!({"status": "expired", "link": link_json(link)}),
        LinkRead::WrongNetwork(link) => json!({"status": "wrong-network", "link": link_json(link)}),
        LinkRead::Invalid => json!({"status": "invalid"}),
    }
}

#[test]
fn read_link_matches_the_web() {
    let cases = cases();
    assert!(cases.len() >= 100, "only {} link vectors", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let network = match case["network"].as_str().unwrap() {
            "Mainnet" => Chain::Mainnet,
            "Testnet" => Chain::Testnet,
            other => panic!("unknown network {other}"),
        };
        let read = read_link(
            case["input"].as_str().unwrap(),
            case["nowMs"].as_u64().unwrap(),
            network,
        );
        let expected = json!({"status": case["status"], "link": case["link"]});
        let mut actual = result_json(&read);
        if actual.get("link").is_none() {
            actual["link"] = Value::Null;
        }
        if actual != expected {
            failures.push(format!(
                "{} ({}):\n  rust: {actual}\n  web:  {expected}",
                case["name"], case["network"]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} link vectors differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn every_status_is_covered() {
    let cases = cases();
    for status in ["ok", "expired", "wrong-network", "invalid"] {
        assert!(
            cases.iter().any(|case| case["status"] == status),
            "no {status} vector"
        );
    }
}
