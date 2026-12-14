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
    #[serde(default)]
    pub sub_deployers: Vec<(String, Vec<String>)>,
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
    #[serde(default)]
    pub sub_deployers: Vec<(String, Vec<String>)>,
}
