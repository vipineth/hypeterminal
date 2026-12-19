//! User-signed actions: plain EIP-712 typed data (`HyperliquidTransaction:<Type>`) under the
//! `HyperliquidSignTransaction` domain, signed by the account's own wallet.
//!
//! One field table per action drives both the EIP-712 struct hash and the JSON the exchange
//! receives, so the two cannot disagree on names, order or values.

use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};

use super::{Address, Chain, FeeRate, WireDecimal, eip712_digest, keccak};

/// A user-signed action with the fields every one of them carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSignedAction {
    pub chain: Chain,
    /// The chain id the wallet signs under, sent as `signatureChainId` (`0x66eee`, `0xa4b1`, …).
    pub signature_chain_id: u64,
    /// Sent as `nonce` or `time`, whichever the action's type names.
    pub nonce: u64,
    pub action: UserAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UserAction {
    ApproveAgent {
        agent_address: Address,
        /// May end in ` valid_until <ms>`. Empty when unnamed.
        #[serde(default)]
        agent_name: String,
    },
    ApproveBuilderFee {
        max_fee_rate: FeeRate,
        builder: Address,
    },
    UsdSend {
        destination: Address,
        amount: WireDecimal,
    },
    SpotSend {
        destination: Address,
        /// `NAME:0x<token id>`.
        token: String,
        amount: WireDecimal,
    },
    Withdraw3 {
        destination: Address,
        amount: WireDecimal,
    },
    UsdClassTransfer {
        amount: WireDecimal,
        to_perp: bool,
    },
    SendAsset {
        destination: Address,
        source_dex: String,
        destination_dex: String,
        token: String,
        amount: WireDecimal,
        #[serde(default)]
        from_sub_account: Option<Address>,
    },
}

/// One EIP-712 field value. The variant fixes the EIP-712 type.
enum Value<'a> {
    String(String),
    Address(&'a Address),
    Bool(bool),
    Uint64(u64),
}

impl Value<'_> {
    fn eip712_type(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::Address(_) => "address",
            Self::Bool(_) => "bool",
            Self::Uint64(_) => "uint64",
        }
    }

    fn encode(&self) -> [u8; 32] {
        let mut word = [0u8; 32];
        match self {
            Self::String(text) => word = keccak(text.as_bytes()),
            Self::Address(address) => word[12..].copy_from_slice(address.as_bytes()),
            Self::Bool(flag) => word[31] = u8::from(*flag),
            Self::Uint64(number) => word[24..].copy_from_slice(&number.to_be_bytes()),
        }
        word
    }
}

impl Serialize for Value<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::String(text) => serializer.serialize_str(text),
            Self::Address(address) => address.serialize(serializer),
            Self::Bool(flag) => serializer.serialize_bool(*flag),
            Self::Uint64(number) => serializer.serialize_u64(*number),
        }
    }
}

type Fields<'a> = Vec<(&'static str, Value<'a>)>;

fn text(value: impl ToString) -> Value<'static> {
    Value::String(value.to_string())
}

impl UserAction {
    /// The JSON `type` and the EIP-712 primary type without its `HyperliquidTransaction:` prefix.
    fn names(&self) -> (&'static str, &'static str) {
        match self {
            Self::ApproveAgent { .. } => ("approveAgent", "ApproveAgent"),
            Self::ApproveBuilderFee { .. } => ("approveBuilderFee", "ApproveBuilderFee"),
            Self::UsdSend { .. } => ("usdSend", "UsdSend"),
            Self::SpotSend { .. } => ("spotSend", "SpotSend"),
            Self::Withdraw3 { .. } => ("withdraw3", "Withdraw"),
            Self::UsdClassTransfer { .. } => ("usdClassTransfer", "UsdClassTransfer"),
            Self::SendAsset { .. } => ("sendAsset", "SendAsset"),
        }
    }

    /// Transfers name their nonce `time`, the rest `nonce`.
    fn nonce_field(&self) -> &'static str {
        match self {
            Self::UsdSend { .. } | Self::SpotSend { .. } | Self::Withdraw3 { .. } => "time",
            _ => "nonce",
        }
    }

    /// The fields between `hyperliquidChain` and the nonce. A destination is typed `string`
    /// in some actions and `address` in others, exactly as the SDK's EIP-712 types say.
    fn fields(&self) -> Fields<'_> {
        match self {
            Self::ApproveAgent {
                agent_address,
                agent_name,
            } => vec![
                ("agentAddress", Value::Address(agent_address)),
                ("agentName", text(agent_name)),
            ],
            Self::ApproveBuilderFee {
                max_fee_rate,
                builder,
            } => vec![
                ("maxFeeRate", text(max_fee_rate.as_str())),
                ("builder", Value::Address(builder)),
            ],
            Self::UsdSend {
                destination,
                amount,
            }
            | Self::Withdraw3 {
                destination,
                amount,
            } => vec![
                ("destination", text(destination)),
                ("amount", text(amount.as_str())),
            ],
            Self::SpotSend {
                destination,
                token,
                amount,
            } => vec![
                ("destination", text(destination)),
                ("token", text(token)),
                ("amount", text(amount.as_str())),
            ],
            Self::UsdClassTransfer { amount, to_perp } => vec![
                ("amount", text(amount.as_str())),
                ("toPerp", Value::Bool(*to_perp)),
            ],
            Self::SendAsset {
                destination,
                source_dex,
                destination_dex,
                token,
                amount,
                from_sub_account,
            } => vec![
                ("destination", text(destination)),
                ("sourceDex", text(source_dex)),
                ("destinationDex", text(destination_dex)),
                ("token", text(token)),
                ("amount", text(amount.as_str())),
                (
                    "fromSubAccount",
                    text(from_sub_account.map(|a| a.to_string()).unwrap_or_default()),
                ),
            ],
        }
    }
}

impl UserSignedAction {
    /// Every signed field in EIP-712 order: `hyperliquidChain`, the action's fields, the nonce.
    fn signed_fields(&self) -> Fields<'_> {
        let chain = match self.chain {
            Chain::Mainnet => "Mainnet",
            Chain::Testnet => "Testnet",
        };
        let mut fields = vec![("hyperliquidChain", text(chain))];
        fields.extend(self.action.fields());
        fields.push((self.action.nonce_field(), Value::Uint64(self.nonce)));
        fields
    }

    /// The digest the wallet signs.
    pub fn digest(&self) -> [u8; 32] {
        let fields = self.signed_fields();
        let members: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{} {name}", value.eip712_type()))
            .collect();
        let type_string = format!(
            "HyperliquidTransaction:{}({})",
            self.action.names().1,
            members.join(",")
        );
        let mut encoded = keccak(type_string.as_bytes()).to_vec();
        for (_, value) in &fields {
            encoded.extend_from_slice(&value.encode());
        }
        eip712_digest(
            "HyperliquidSignTransaction",
            self.signature_chain_id,
            &keccak(&encoded),
        )
    }
}

/// `{"type", "signatureChainId", "hyperliquidChain", …fields, "nonce"|"time"}`.
impl Serialize for UserSignedAction {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let fields = self.signed_fields();
        let mut map = serializer.serialize_map(Some(fields.len() + 2))?;
        map.serialize_entry("type", self.action.names().0)?;
        map.serialize_entry(
            "signatureChainId",
            &format!("{:#x}", self.signature_chain_id),
        )?;
        for (name, value) in &fields {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}
