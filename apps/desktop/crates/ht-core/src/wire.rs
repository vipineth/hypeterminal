//! Info API responses exactly as Hyperliquid sends them. Numbers stay strings.
//!
//! Fields the domain reads are required. Fields it ignores are optional, so API drift in them
//! cannot break parsing.

use serde::{Deserialize, Serialize};

/// `{"type":"perpDexs"}`. Slot 0 is the main dex and is always `null`.
pub type PerpDexs = Vec<Option<PerpDex>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerpDex {
    pub name: String,
    pub full_name: Option<String>,
    pub deployer: Option<String>,
    pub oracle_updater: Option<String>,
    pub fee_recipient: Option<String>,
    #[serde(default)]
    pub asset_to_streaming_oi_cap: Vec<(String, String)>,
    /// Each permission and who holds it. A permission is a name (`"setOracle"`), or a map on
    /// testnet (`{"hip3Star": "setOracle"}`); nothing reads them, so both stay raw.
    #[serde(default)]
    pub sub_deployers: Vec<(serde_json::Value, Vec<String>)>,
    #[serde(default)]
    pub asset_to_funding_multiplier: Vec<(String, String)>,
    #[serde(default)]
    pub asset_to_funding_interest_rate: Vec<(String, String)>,
    #[serde(default)]
    pub asset_to_funding_clamp: Vec<(String, String)>,
    pub deployer_fee_scale: Option<String>,
    pub last_deployer_fee_scale_change_time: Option<String>,
}

/// `{"type":"meta","dex":...}`, one per dex slot in `allPerpMetas`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerpMeta {
    pub universe: Vec<PerpAsset>,
    #[serde(default)]
    pub margin_tables: Vec<(u32, MarginTable)>,
    pub collateral_token: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerpAsset {
    pub name: String,
    pub sz_decimals: u32,
    pub max_leverage: u32,
    pub margin_table_id: Option<u32>,
    pub only_isolated: Option<bool>,
    pub is_delisted: Option<bool>,
    /// `"noCross"` or `"strictIsolated"` today. Kept a string so new modes surface as a parse issue.
    pub margin_mode: Option<String>,
    pub growth_mode: Option<String>,
    pub last_growth_mode_change_time: Option<String>,
    pub deployer_fee_scale: Option<String>,
    pub last_fee_scale_change_time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginTable {
    pub description: String,
    pub margin_tiers: Vec<MarginTier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginTier {
    pub lower_bound: String,
    pub max_leverage: u32,
}

/// `{"type":"spotMeta"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotMeta {
    pub universe: Vec<SpotPair>,
    pub tokens: Vec<SpotToken>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotPair {
    /// `[base, quote]` token indices.
    pub tokens: Vec<u32>,
    pub name: String,
    pub index: u32,
    pub is_canonical: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotToken {
    pub name: String,
    pub sz_decimals: u32,
    pub wei_decimals: i32,
    pub index: u32,
    pub token_id: String,
    pub is_canonical: bool,
    pub evm_contract: Option<EvmContract>,
    pub full_name: Option<String>,
    pub deployer_trading_fee_share: String,
    pub deployer_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvmContract {
    pub address: String,
    pub evm_extra_wei_decimals: i32,
}

/// `{"type":"outcomeMeta"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeMeta {
    pub outcomes: Vec<OutcomeSpec>,
    pub questions: Vec<OutcomeQuestion>,
    #[serde(default)]
    pub deployers: Vec<OutcomeDeployer>,
    pub fee_scale: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeSpec {
    pub outcome: u32,
    pub name: String,
    pub description: String,
    pub side_specs: Vec<SideSpec>,
    pub quote_token: String,
    pub deployer: Option<String>,
    pub venue: Option<String>,
    pub deployer_fee_scale: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideSpec {
    pub name: String,
    pub token: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeQuestion {
    pub question: u32,
    pub name: String,
    pub description: String,
    pub fallback_outcome: u32,
    pub named_outcomes: Vec<u32>,
    pub settled_named_outcomes: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeDeployer {
    pub deployer: String,
    pub venue: Option<String>,
    /// Each permission and who holds it. A permission is a name (`"setOracle"`), or a map on
    /// testnet (`{"hip3Star": "setOracle"}`); nothing reads them, so both stay raw.
    #[serde(default)]
    pub sub_deployers: Vec<(serde_json::Value, Vec<String>)>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Testnet's `perpDexs` names one sub-deployer permission as a map. Every shape round-trips.
    #[test]
    fn sub_deployer_permissions_keep_either_shape() {
        let raw = json!({
            "name": "ignp", "fullName": null, "deployer": null, "oracleUpdater": null,
            "feeRecipient": null,
            "subDeployers": [
                [{"hip3Star": "setOracle"}, ["0x62045ccfe92610016c22f09da0fb21d10af6c2b3"]],
                ["setOracle", ["0x84a5e4e576ffb8b6a5accee6e5185f72d064c71e"]],
            ],
            "deployerFeeScale": null, "lastDeployerFeeScaleChangeTime": null,
        });
        let dex: PerpDex = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(dex.sub_deployers.len(), 2);
        assert_eq!(dex.sub_deployers[1].0, json!("setOracle"));
        let back = serde_json::to_value(&dex).unwrap();
        assert_eq!(back["subDeployers"], raw["subDeployers"]);
    }
}
