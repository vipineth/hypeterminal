//! Hyperliquid action signing, byte for byte what `@nktkas/hyperliquid` (the web app's SDK)
//! produces. Pure: no IO, no key storage. `fixtures/vectors/signing.json` holds the SDK's own
//! hashes, digests, signatures and request bodies, and the parity test asserts every one.

mod key;
mod l1;
mod user;
mod values;

use serde::Serialize;
use sha3::{Digest, Keccak256};

pub use key::{KeyError, PrivateKey, Signature, recover_address, sign};
pub use l1::{
    BatchModifyAction, BuilderFee, CancelAction, CancelByCloidAction, CancelByCloidWire,
    CancelWire, Grouping, L1Action, ModifyAction, ModifyWire, OrderAction, OrderKind, OrderRef,
    OrderWire, ScheduleCancelAction, Tif, TpSl, TwapCancelAction, TwapDetails, TwapOrderAction,
    TwapTrigger, TwapWire, UpdateIsolatedMarginAction, UpdateLeverageAction, action_hash,
    l1_digest,
};
pub use user::{UserAction, UserSignedAction};
pub use values::{Address, Cloid, FeeRate, ValueError, WireDecimal};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chain {
    Mainnet,
    Testnet,
}

/// What to POST to `/exchange`: the signature and the exact JSON body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedRequest {
    pub signature: Signature,
    pub body: String,
}

/// The SDK's body: `{action, signature, nonce, vaultAddress?, expiresAfter?}` in that order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExchangeBody<'a, A> {
    action: &'a A,
    signature: &'a Signature,
    nonce: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    vault_address: Option<&'a Address>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_after: Option<u64>,
}

impl<A: Serialize> ExchangeBody<'_, A> {
    fn to_json(&self) -> String {
        serde_json::to_string(self).expect("request bodies always encode")
    }
}

/// Hashes, signs and wraps an L1 action, as an agent (or the account itself) would.
pub fn sign_l1_action(
    key: &PrivateKey,
    action: &L1Action,
    nonce: u64,
    chain: Chain,
    vault_address: Option<&Address>,
    expires_after: Option<u64>,
) -> SignedRequest {
    let hash = action_hash(action, nonce, vault_address, expires_after);
    let signature = sign(&l1_digest(&hash, chain), key);
    let body = ExchangeBody {
        action,
        signature: &signature,
        nonce,
        vault_address,
        expires_after,
    }
    .to_json();
    SignedRequest { signature, body }
}

/// Signs and wraps a user-signed action. The body's nonce is the action's own.
pub fn sign_user_signed_action(key: &PrivateKey, action: &UserSignedAction) -> SignedRequest {
    let signature = sign(&action.digest(), key);
    let body = ExchangeBody {
        action,
        signature: &signature,
        nonce: action.nonce,
        vault_address: None,
        expires_after: None,
    }
    .to_json();
    SignedRequest { signature, body }
}

fn keccak(bytes: &[u8]) -> [u8; 32] {
    Keccak256::digest(bytes).into()
}

/// `keccak256(0x1901 ‖ domainSeparator ‖ structHash)` for a domain of name, version `"1"`,
/// chain id and the zero verifying contract.
fn eip712_digest(name: &str, chain_id: u64, struct_hash: &[u8; 32]) -> [u8; 32] {
    let mut domain = Vec::with_capacity(160);
    domain.extend_from_slice(&keccak(
        b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",
    ));
    domain.extend_from_slice(&keccak(name.as_bytes()));
    domain.extend_from_slice(&keccak(b"1"));
    domain.extend_from_slice(&[0u8; 24]);
    domain.extend_from_slice(&chain_id.to_be_bytes());
    domain.extend_from_slice(&[0u8; 32]);

    let mut message = Vec::with_capacity(66);
    message.extend_from_slice(b"\x19\x01");
    message.extend_from_slice(&keccak(&domain));
    message.extend_from_slice(struct_hash);
    keccak(&message)
}
