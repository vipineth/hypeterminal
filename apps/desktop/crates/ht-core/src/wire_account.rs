//! Account info and subscription payloads exactly as Hyperliquid sends them
//! (`@nktkas/hyperliquid` 0.33 types). Numbers stay strings.
//!
//! Fields the domain reads are required. Fields it ignores are optional, so API drift in them
//! cannot break parsing.

use serde::{Deserialize, Serialize};

/// `{"type":"clearinghouseState"}`: one perp dex's ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearinghouseState {
    pub margin_summary: MarginSummary,
    pub cross_margin_summary: MarginSummary,
    pub cross_maintenance_margin_used: String,
    pub withdrawable: String,
    pub asset_positions: Vec<AssetPosition>,
    pub time: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginSummary {
    pub account_value: String,
    pub total_ntl_pos: String,
    pub total_raw_usd: String,
    pub total_margin_used: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetPosition {
    /// `"oneWay"` today.
    #[serde(rename = "type")]
    pub kind: String,
    pub position: Position,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub coin: String,
    /// Signed size: negative is short.
    pub szi: String,
    pub leverage: Leverage,
    pub entry_px: String,
    pub position_value: String,
    pub unrealized_pnl: String,
    pub return_on_equity: String,
    pub liquidation_px: Option<String>,
    pub margin_used: String,
    pub max_leverage: u32,
    pub cum_funding: CumFunding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Leverage {
    Cross {
        value: u32,
    },
    Isolated {
        value: u32,
        #[serde(rename = "rawUsd")]
        raw_usd: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CumFunding {
    pub all_time: String,
    pub since_open: String,
    pub since_change: String,
}

/// `{"type":"allDexsClearinghouseState"}`: every dex's ledger, main dex first as `""`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllDexsClearinghouseState {
    pub user: String,
    pub clearinghouse_states: Vec<(String, ClearinghouseState)>,
}

/// `{"type":"spotClearinghouseState"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotClearinghouseState {
    pub balances: Vec<SpotBalance>,
    /// Unified and portfolio accounts: what each token index can still spend.
    pub token_to_available_after_maintenance: Option<Vec<(u32, String)>>,
    pub portfolio_margin_enabled: Option<bool>,
    pub portfolio_margin_ratio: Option<String>,
    pub evm_escrows: Option<Vec<EvmEscrow>>,
    pub token_to_portfolio_borrow_ratio: Option<Vec<(u32, String)>>,
    pub token_to_portfolio_supply_ratio: Option<Vec<(u32, String)>>,
}

/// A token balance, or an outcome side (`+<encoding>`) or settled outcome (`o<outcome>`), which
/// carry no `token`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotBalance {
    pub coin: String,
    pub token: Option<u32>,
    pub total: String,
    pub hold: String,
    pub entry_ntl: String,
    pub spot_hold: Option<String>,
    pub ltv: Option<String>,
    pub borrowed: Option<String>,
    pub supplied: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvmEscrow {
    pub coin: String,
    pub token: u32,
    pub total: String,
}

/// `{"type":"userAbstraction"}`: `"unifiedAccount" | "portfolioMargin" | "disabled" | "default"`.
/// Kept a string so a new mode parses as `AccountMode::Unknown`.
pub type UserAbstraction = String;

/// `webData3.userState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebData3UserState {
    pub user: String,
    pub agent_address: Option<String>,
    pub agent_valid_until: Option<u64>,
    pub cum_ledger: String,
    pub server_time: u64,
    pub is_vault: bool,
    pub opt_out_of_spot_dusting: Option<bool>,
    pub dex_abstraction_enabled: Option<bool>,
    pub abstraction: Option<String>,
}

/// `{"type":"activeAssetData"}`: what one user can trade on one coin, `[buy, sell]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAssetData {
    pub user: String,
    pub coin: String,
    pub leverage: Leverage,
    pub max_trade_szs: [String; 2],
    pub available_to_trade: [String; 2],
    pub mark_px: String,
}

/// `{"type":"frontendOpenOrders"}`, one order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrontendOpenOrder {
    pub coin: String,
    /// `"B"` buys, `"A"` sells.
    pub side: String,
    pub limit_px: String,
    pub sz: String,
    pub oid: u64,
    pub timestamp: u64,
    pub orig_sz: String,
    pub trigger_condition: String,
    pub is_trigger: bool,
    pub trigger_px: String,
    #[serde(default)]
    pub children: Vec<FrontendOpenOrder>,
    pub is_position_tpsl: bool,
    pub reduce_only: bool,
    /// `"Limit"`, `"Stop Market"`, `"Take Profit Limit"`, ... The domain matches on prefixes and
    /// suffixes, so it stays a string.
    pub order_type: String,
    pub tif: Option<String>,
    pub cloid: Option<String>,
}

/// `{"type":"userFills"}`, one fill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserFill {
    pub coin: String,
    pub px: String,
    pub sz: String,
    pub side: String,
    pub time: u64,
    pub start_position: String,
    pub dir: String,
    pub closed_pnl: String,
    pub hash: String,
    pub oid: u64,
    pub crossed: bool,
    pub fee: String,
    pub builder_fee: Option<String>,
    pub tid: u64,
    pub fee_token: String,
    pub fee_trial_escrow: Option<String>,
    pub twap_id: Option<u64>,
    pub cloid: Option<String>,
    pub liquidation: Option<FillLiquidation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillLiquidation {
    pub liquidated_user: Option<String>,
    pub mark_px: String,
    pub method: String,
}

/// `TwapState`: one running TWAP, as `twapStates` and `twapHistory` carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwapState {
    pub coin: String,
    pub executed_ntl: String,
    pub executed_sz: String,
    pub minutes: u64,
    pub randomize: Option<bool>,
    pub reduce_only: bool,
    /// `"B"` buys, `"A"` sells.
    pub side: String,
    pub stop_px: Option<String>,
    pub sz: String,
    /// Start time, ms since epoch.
    pub timestamp: u64,
    pub trigger: Option<TwapTrigger>,
    pub user: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapTrigger {
    pub px: String,
    pub above: bool,
}

/// `{"type":"historicalOrders"}`, one order at one status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoricalOrder {
    pub order: FrontendOpenOrder,
    /// `OrderProcessingStatus`: `"filled"`, `"canceled"`, `"outcomeSettledCanceled"`, ... Shown
    /// as sent, so it stays a string.
    pub status: String,
    pub status_timestamp: u64,
}

/// `{"type":"userFunding"}`, one payment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserFunding {
    pub time: u64,
    pub hash: String,
    pub delta: FundingDelta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FundingDelta {
    /// `"funding"`.
    #[serde(rename = "type")]
    pub kind: String,
    pub coin: String,
    pub usdc: String,
    pub szi: String,
    pub funding_rate: String,
    pub n_samples: Option<u32>,
}

/// The `userFundings` subscription's rows: the same payment without the hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserFundingsEvent {
    pub user: String,
    pub fundings: Vec<FundingPayment>,
    pub is_snapshot: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FundingPayment {
    pub time: u64,
    pub coin: String,
    pub usdc: String,
    pub szi: String,
    pub funding_rate: String,
    pub n_samples: Option<u32>,
}

/// `{"type":"settledOutcome"}`; `null` for an outcome that never settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettledOutcome {
    pub spec: crate::wire::OutcomeSpec,
    pub settle_fraction: String,
    pub details: String,
    pub question: Option<SettledQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettledQuestion {
    pub question: SettledQuestionId,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettledQuestionId {
    Active(u32),
    Settled(u32),
}
