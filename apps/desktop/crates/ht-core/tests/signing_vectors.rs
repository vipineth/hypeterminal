//! Parity with the web app's SDK: `fixtures/vectors/signing.json` is `@nktkas/hyperliquid` signing
//! fixed actions with public test keys (`scripts/gen-vectors-signing.ts`). Each action is rebuilt
//! from the params the SDK was given, and every hash, digest, signature and body must match.

use std::path::Path;

use ht_core::signing::{
    Address, Chain, L1Action, PrivateKey, UserAction, UserSignedAction, action_hash, l1_digest,
    recover_address, sign_l1_action, sign_user_signed_action,
};
use serde_json::Value;

fn vectors(group: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vectors/signing.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let vectors: Value = serde_json::from_str(&text).unwrap();
    vectors[group].as_array().unwrap().clone()
}

fn hex(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

fn chain(vector: &Value) -> Chain {
    match vector["chain"].as_str().unwrap() {
        "mainnet" => Chain::Mainnet,
        "testnet" => Chain::Testnet,
        other => panic!("unknown chain {other}"),
    }
}

/// `{"type": …, …params}`, the object the SDK validates before signing.
fn tagged_params(vector: &Value) -> Value {
    let mut action = vector["params"].as_object().unwrap().clone();
    action.insert("type".into(), vector["type"].clone());
    Value::Object(action)
}

/// Collects every difference so one run shows them all.
#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    fn expect(&mut self, name: &str, what: &str, actual: impl Into<Value>, expected: &Value) {
        let actual = actual.into();
        if &actual != expected {
            self.0.push(format!(
                "{name}: {what}\n  rust: {actual}\n  sdk:  {expected}"
            ));
        }
    }

    fn assert_none(self, group: &str, total: usize) {
        let shown = &self.0[..self.0.len().min(10)];
        assert!(
            self.0.is_empty(),
            "{} of {total} {group} vectors differ:\n{}",
            self.0.len(),
            shown.join("\n")
        );
    }
}

#[test]
fn l1_actions_match_the_sdk() {
    let vectors = vectors("l1");
    assert!(vectors.len() >= 300, "only {} l1 vectors", vectors.len());
    let mut failures = Failures::default();
    for vector in &vectors {
        let name = vector["name"].as_str().unwrap();

        let action: L1Action = serde_json::from_value(tagged_params(vector))
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let key = PrivateKey::from_hex(vector["key"].as_str().unwrap()).unwrap();
        let nonce = vector["nonce"].as_u64().unwrap();
        let vault = vector["vaultAddress"]
            .as_str()
            .map(|vault| Address::parse(vault).unwrap());
        let expires_after = vector["expiresAfter"].as_u64();

        failures.expect(
            name,
            "address",
            key.address().to_string(),
            &vector["address"],
        );
        let hash = action_hash(&action, nonce, vault.as_ref(), expires_after);
        failures.expect(name, "action hash", hex(&hash), &vector["actionHash"]);
        let digest = l1_digest(&hash, chain(vector));
        failures.expect(name, "digest", hex(&digest), &vector["digest"]);

        let signed = sign_l1_action(
            &key,
            &action,
            nonce,
            chain(vector),
            vault.as_ref(),
            expires_after,
        );
        let signature = serde_json::to_value(signed.signature).unwrap();
        failures.expect(name, "signature", signature, &vector["signature"]);
        failures.expect(name, "body", signed.body, &vector["body"]);
        let recovered = recover_address(&digest, &signed.signature).unwrap();
        failures.expect(
            name,
            "recovered address",
            recovered.to_string(),
            &vector["address"],
        );
    }
    failures.assert_none("l1", vectors.len());
}

#[test]
fn user_signed_actions_match_the_sdk() {
    let vectors = vectors("userSigned");
    assert!(vectors.len() >= 90, "only {} user vectors", vectors.len());
    let mut failures = Failures::default();
    for vector in &vectors {
        let name = vector["name"].as_str().unwrap();

        let payload: UserAction = serde_json::from_value(tagged_params(vector))
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let chain_id = vector["signatureChainId"].as_str().unwrap();
        let action = UserSignedAction {
            chain: chain(vector),
            signature_chain_id: u64::from_str_radix(&chain_id[2..], 16).unwrap(),
            nonce: vector["nonce"].as_u64().unwrap(),
            action: payload,
        };
        let key = PrivateKey::from_hex(vector["key"].as_str().unwrap()).unwrap();

        failures.expect(
            name,
            "address",
            key.address().to_string(),
            &vector["address"],
        );
        let digest = action.digest();
        failures.expect(name, "digest", hex(&digest), &vector["digest"]);
        let signed = sign_user_signed_action(&key, &action);
        let signature = serde_json::to_value(signed.signature).unwrap();
        failures.expect(name, "signature", signature, &vector["signature"]);
        failures.expect(name, "body", signed.body, &vector["body"]);
        let recovered = recover_address(&digest, &signed.signature).unwrap();
        failures.expect(
            name,
            "recovered address",
            recovered.to_string(),
            &vector["address"],
        );
    }
    failures.assert_none("user-signed", vectors.len());
}
