//! L1 actions: msgpack-hashed, then signed by a phantom `Agent` under the `Exchange` domain.
//!
//! Field order is declaration order, and it must match the SDK's valibot schema for the action
//! (`@nktkas/hyperliquid` `api/exchange/_methods/<type>.js`), because the msgpack bytes are hashed.
//! Optional fields the SDK leaves out are skipped, never written as nil.

use serde::{Deserialize, Serialize};

use super::{Address, Chain, Cloid, WireDecimal, eip712_digest, keccak};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum L1Action {
    Order(OrderAction),
    Cancel(CancelAction),
    CancelByCloid(CancelByCloidAction),
    Modify(ModifyAction),
    BatchModify(BatchModifyAction),
    ScheduleCancel(ScheduleCancelAction),
    UpdateLeverage(UpdateLeverageAction),
    UpdateIsolatedMargin(UpdateIsolatedMarginAction),
    TwapOrder(TwapOrderAction),
    TwapCancel(TwapCancelAction),
    /// Does nothing but use up its nonce: `{"type":"noop"}`.
    Noop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderAction {
    pub orders: Vec<OrderWire>,
    #[serde(default)]
    pub grouping: Grouping,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder: Option<BuilderFee>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderWire {
    #[serde(rename = "a")]
    pub asset: u64,
    #[serde(rename = "b")]
    pub is_buy: bool,
    #[serde(rename = "p")]
    pub price: WireDecimal,
    #[serde(rename = "s")]
    pub size: WireDecimal,
    #[serde(rename = "r")]
    pub reduce_only: bool,
    #[serde(rename = "t")]
    pub kind: OrderKind,
    #[serde(rename = "c", default, skip_serializing_if = "Option::is_none")]
    pub cloid: Option<Cloid>,
}

/// `{"limit":{"tif":"Gtc"}}` or `{"trigger":{"isMarket":true,"triggerPx":"…","tpsl":"tp"}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OrderKind {
    Limit {
        tif: Tif,
    },
    Trigger {
        is_market: bool,
        trigger_px: WireDecimal,
        tpsl: TpSl,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tif {
    Gtc,
    Ioc,
    Alo,
    /// Ioc that the UI labels as a market order. The web sends it for every market order.
    FrontendMarket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TpSl {
    Tp,
    Sl,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Grouping {
    #[default]
    Na,
    NormalTpsl,
    PositionTpsl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuilderFee {
    #[serde(rename = "b")]
    pub builder: Address,
    /// Tenths of a basis point.
    #[serde(rename = "f")]
    pub fee: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelAction {
    pub cancels: Vec<CancelWire>,
    /// Prioritize the cancel in the mempool. Sent only when set.
    #[serde(rename = "f", default, skip_serializing_if = "is_false")]
    pub fast: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelWire {
    #[serde(rename = "a")]
    pub asset: u64,
    #[serde(rename = "o")]
    pub oid: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelByCloidAction {
    pub cancels: Vec<CancelByCloidWire>,
    #[serde(rename = "f", default, skip_serializing_if = "is_false")]
    pub fast: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelByCloidWire {
    pub asset: u64,
    pub cloid: Cloid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifyAction {
    pub oid: OrderRef,
    pub order: OrderWire,
    /// Place the new order even if the cancel failed. Sent only when set.
    #[serde(rename = "a", default, skip_serializing_if = "is_false")]
    pub always_place: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchModifyAction {
    pub modifies: Vec<ModifyWire>,
    #[serde(rename = "a", default, skip_serializing_if = "is_false")]
    pub always_place: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModifyWire {
    pub oid: OrderRef,
    pub order: OrderWire,
}

/// An exchange order id (an integer) or a cloid (a hex string).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OrderRef {
    Oid(u64),
    Cloid(Cloid),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleCancelAction {
    /// Ms since epoch. `None` clears every scheduled cancel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLeverageAction {
    pub asset: u64,
    pub is_cross: bool,
    pub leverage: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateIsolatedMarginAction {
    pub asset: u64,
    pub is_buy: bool,
    /// Signed USDC change in micro units (1_000_000 = $1).
    pub ntli: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapOrderAction {
    pub twap: TwapWire,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<TwapDetails>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapWire {
    #[serde(rename = "a")]
    pub asset: u64,
    #[serde(rename = "b")]
    pub is_buy: bool,
    #[serde(rename = "s")]
    pub size: WireDecimal,
    #[serde(rename = "r")]
    pub reduce_only: bool,
    #[serde(rename = "m")]
    pub minutes: u32,
    #[serde(rename = "t")]
    pub randomize: bool,
}

/// Both fields are always written, as `nil` when unset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapDetails {
    #[serde(rename = "t")]
    pub trigger: Option<TwapTrigger>,
    #[serde(rename = "s")]
    pub stop_px: Option<WireDecimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapTrigger {
    #[serde(rename = "p")]
    pub px: WireDecimal,
    /// Activate when the mark is above (`true`) or below (`false`) `px`.
    #[serde(rename = "a")]
    pub above: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapCancelAction {
    #[serde(rename = "a")]
    pub asset: u64,
    #[serde(rename = "t")]
    pub twap_id: u64,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl L1Action {
    /// The msgpack bytes the action hash covers (structs as maps, in field order).
    pub fn msgpack(&self) -> Vec<u8> {
        rmp_serde::to_vec_named(self).expect("action types always encode")
    }
}

/// `createL1ActionHash`: keccak256 of the msgpack action, the nonce (u64 BE), a vault flag byte
/// with the vault address after a `1`, and, when set, a `0` byte then `expiresAfter` (u64 BE).
pub fn action_hash(
    action: &L1Action,
    nonce: u64,
    vault_address: Option<&Address>,
    expires_after: Option<u64>,
) -> [u8; 32] {
    let mut bytes = action.msgpack();
    bytes.extend_from_slice(&nonce.to_be_bytes());
    match vault_address {
        Some(vault) => {
            bytes.push(1);
            bytes.extend_from_slice(vault.as_bytes());
        }
        None => bytes.push(0),
    }
    if let Some(expires_after) = expires_after {
        bytes.push(0);
        bytes.extend_from_slice(&expires_after.to_be_bytes());
    }
    keccak(&bytes)
}

/// The EIP-712 digest of `Agent { source, connectionId: action_hash }` under the `Exchange`
/// domain (chain id 1337). `source` is `"a"` on mainnet and `"b"` on testnet.
pub fn l1_digest(action_hash: &[u8; 32], chain: Chain) -> [u8; 32] {
    let source = match chain {
        Chain::Mainnet => "a",
        Chain::Testnet => "b",
    };
    let mut agent = Vec::with_capacity(96);
    agent.extend_from_slice(&keccak(b"Agent(string source,bytes32 connectionId)"));
    agent.extend_from_slice(&keccak(source.as_bytes()));
    agent.extend_from_slice(action_hash);
    eip712_digest("Exchange", 1337, &keccak(&agent))
}
