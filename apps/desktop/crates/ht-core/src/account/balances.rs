//! Balance rows, spend limits, held outcomes and the account summary. Port of
//! `apps/terminal/src/domain/trade/balances.ts`.

use serde::Serialize;

use super::outcome_label::{OutcomeInfos, OutcomeTime, get_outcome_label};
use super::state::{
    AccountMode, AccountState, CollateralSource, Ledger, MAIN_DEX, MainTransfer, ReadyAccount,
    SharedMode, TransferLimit, get_collateral_source, get_spot_available, get_spot_limit,
    get_transfer_limit,
};
use super::transfer::{Venue, VenueRoute};
use crate::big::Big;
use crate::market::{
    DEFAULT_QUOTE_TOKEN, Dex, Market, OutcomeCoin, QuoteToken, parse_outcome_coin,
};
use crate::wire_account::ClearinghouseState;

/// `SMALL_BALANCE_THRESHOLD_USD`.
const SMALL_BALANCE_THRESHOLD_USD: &str = "1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpendPlace {
    Perp,
    Spot,
}

pub fn get_spend_limit(account: &AccountState, place: SpendPlace, token: &str) -> TransferLimit {
    if place == SpendPlace::Perp {
        return get_transfer_limit(account, MainTransfer::PerpToSpot);
    }
    match account {
        AccountState::Ready(account) => get_spot_limit(account, token),
        _ => TransferLimit::Pending,
    }
}

/// Spot tokens with something to send; outcome holdings never qualify.
pub fn get_spendable_spot_tokens(account: &ReadyAccount) -> Vec<String> {
    account
        .spot
        .balances
        .iter()
        .filter(|balance| {
            parse_outcome_coin(&balance.coin).is_none()
                && get_spot_available(account, &balance.coin)
                    .is_some_and(|available| Big::safe(&available).gt(&Big::zero()))
        })
        .map(|balance| balance.coin.clone())
        .collect()
}

/// `isAmountWithinBalance` for a ready limit, any positive amount when only the exchange can
/// check, nothing while pending.
pub fn is_within_spend_limit(amount: &str, limit: &TransferLimit) -> bool {
    let amount = Big::safe(amount);
    match limit {
        TransferLimit::Ready { amount: available } => {
            amount.gt(&Big::zero()) && amount.le(&Big::safe(available))
        }
        TransferLimit::UnverifiedTransferLimit => amount.gt(&Big::zero()),
        TransferLimit::Pending => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceRow {
    pub key: String,
    pub asset: String,
    pub dex_label: Option<String>,
    pub available: Option<String>,
    pub in_order: String,
    pub total: String,
    pub usd_value: String,
    pub entry_ntl: String,
    pub transfer: Option<VenueRoute>,
    pub can_send: bool,
    #[serde(flatten)]
    pub kind: BalanceKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BalanceKind {
    Perp,
    Spot,
    Outcome(OutcomeHolding),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutcomeHolding {
    pub label: String,
    pub side: Option<String>,
    pub context: Option<String>,
    pub time: Option<OutcomeTime>,
    pub settled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HeldOutcomes {
    pub active: Vec<u64>,
    pub settled: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SettledLookup {
    pub outcome: u64,
    pub enabled: bool,
}

/// Outcomes with a nonzero balance, active and settled, in balance order.
pub fn get_held_outcomes(account: &AccountState) -> HeldOutcomes {
    let mut held = HeldOutcomes::default();
    let AccountState::Ready(account) = account else {
        return held;
    };
    for balance in &account.spot.balances {
        let Some(coin) = parse_outcome_coin(&balance.coin) else {
            continue;
        };
        if Big::safe(&balance.total).is_zero() {
            continue;
        }
        let list = match coin {
            OutcomeCoin::Settled { .. } => &mut held.settled,
            _ => &mut held.active,
        };
        if !list.contains(&coin.outcome()) {
            list.push(coin.outcome());
        }
    }
    held
}

/// Held active outcomes the outcome meta does not list (settled since it was fetched).
pub fn get_unlisted_outcomes(held: &HeldOutcomes, meta: Option<&OutcomeInfos>) -> Vec<u64> {
    meta.map_or_else(Vec::new, |meta| {
        held.active
            .iter()
            .copied()
            .filter(|outcome| !meta.contains_key(outcome))
            .collect()
    })
}

/// Settled outcomes to look up: every settled holding, then each unlisted one once `checked`
/// says it settled.
pub fn get_settled_lookups(
    held: &HeldOutcomes,
    unlisted: &[u64],
    checked: &[bool],
) -> Vec<SettledLookup> {
    held.settled
        .iter()
        .map(|&outcome| SettledLookup {
            outcome,
            enabled: true,
        })
        .chain(
            unlisted
                .iter()
                .enumerate()
                .map(|(i, &outcome)| SettledLookup {
                    outcome,
                    enabled: checked.get(i) == Some(&true),
                }),
        )
        .collect()
}

/// Decimals a balance shows: cents for perps, whole contracts for outcomes, the token's own for
/// spot.
pub fn get_balance_decimals(row: &BalanceRow, token_decimals: Option<u32>) -> u32 {
    match row.kind {
        BalanceKind::Perp => 2,
        BalanceKind::Outcome(_) => 0,
        BalanceKind::Spot => token_decimals.unwrap_or(2),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Balances {
    Loading,
    Error,
    #[serde(rename_all = "camelCase")]
    Ready {
        perp: Vec<BalanceRow>,
        spot: Vec<BalanceRow>,
        total_usd: String,
        is_empty: bool,
    },
}

/// One row per funded perp dex. `None` while a builder dex's collateral is still loading.
fn perp_rows(
    account: &ReadyAccount,
    dexes: &[Dex],
    dexes_loading: bool,
) -> Option<Vec<BalanceRow>> {
    let mut rows = Vec::new();
    for (name, state) in account.dexes() {
        let account_value = &state.margin_summary.account_value;
        if !Big::safe(account_value).gt(&Big::zero()) {
            continue;
        }
        let is_main = name == MAIN_DEX;
        let collateral = if is_main {
            Some(DEFAULT_QUOTE_TOKEN)
        } else {
            dexes
                .iter()
                .find(|entry| entry.name == *name)
                .map(|entry| entry.collateral_token.name.as_str())
        };
        if collateral.is_none_or(str::is_empty) && dexes_loading {
            return None;
        }
        let transfer = if is_main {
            VenueRoute {
                from: Venue::main_perp(),
                to: Venue::Spot,
            }
        } else {
            VenueRoute {
                from: Venue::dex(name),
                to: if collateral == Some(DEFAULT_QUOTE_TOKEN) {
                    Venue::main_perp()
                } else {
                    Venue::Spot
                },
            }
        };
        rows.push(BalanceRow {
            key: format!("perp:{name}"),
            asset: collateral.unwrap_or(name).to_owned(),
            dex_label: (!is_main).then(|| name.clone()),
            available: Some(state.withdrawable.clone()),
            in_order: state.margin_summary.total_margin_used.clone(),
            total: account_value.clone(),
            usd_value: account_value.clone(),
            entry_ntl: account_value.clone(),
            transfer: Some(transfer),
            can_send: is_main,
            kind: BalanceKind::Perp,
        });
    }
    Some(rows)
}

fn spot_rows(account: &ReadyAccount, outcomes: Option<&OutcomeInfos>) -> Vec<BalanceRow> {
    let mut rows = Vec::new();
    for balance in &account.spot.balances {
        if Big::safe(&balance.total).is_zero() {
            continue;
        }
        if let Some(coin) = parse_outcome_coin(&balance.coin) {
            let info = outcomes.and_then(|outcomes| outcomes.get(&coin.outcome()));
            let label = get_outcome_label(coin, info);
            rows.push(BalanceRow {
                key: format!("outcome:{}", balance.coin),
                asset: balance.coin.clone(),
                dex_label: None,
                available: get_spot_available(account, &balance.coin),
                in_order: balance.hold.clone(),
                total: balance.total.clone(),
                usd_value: balance.entry_ntl.clone(),
                entry_ntl: balance.entry_ntl.clone(),
                transfer: None,
                can_send: false,
                kind: BalanceKind::Outcome(OutcomeHolding {
                    label: label
                        .as_ref()
                        .map_or_else(|| balance.coin.clone(), |label| label.title.clone()),
                    side: label.as_ref().and_then(|label| label.side.clone()),
                    context: label.as_ref().and_then(|label| label.context.clone()),
                    time: label.as_ref().and_then(|label| label.time),
                    settled: matches!(coin, OutcomeCoin::Settled { .. })
                        || info.is_some_and(|info| info.settled),
                }),
            });
            continue;
        }
        let is_quote = balance.coin == DEFAULT_QUOTE_TOKEN;
        let per_dex = matches!(account.ledger, Ledger::PerDex { .. });
        rows.push(BalanceRow {
            key: format!("spot:{}", balance.coin),
            asset: balance.coin.clone(),
            dex_label: None,
            available: get_spot_available(account, &balance.coin),
            in_order: balance.hold.clone(),
            total: balance.total.clone(),
            usd_value: if is_quote {
                balance.total.clone()
            } else {
                balance.entry_ntl.clone()
            },
            entry_ntl: balance.entry_ntl.clone(),
            transfer: (is_quote && per_dex).then(|| VenueRoute {
                from: Venue::Spot,
                to: Venue::main_perp(),
            }),
            can_send: true,
            kind: BalanceKind::Spot,
        });
    }
    rows.sort_by(|a, b| Big::safe(&b.usd_value).cmp(&Big::safe(&a.usd_value)));
    rows
}

fn sum_usd<'a>(rows: impl IntoIterator<Item = &'a BalanceRow>) -> Big {
    rows.into_iter()
        .fold(Big::zero(), |sum, row| sum.plus(&Big::safe(&row.usd_value)))
}

fn is_visible(row: &BalanceRow, hide_small: bool) -> bool {
    !hide_small
        || Big::safe(&row.usd_value).ge(&Big::parse(SMALL_BALANCE_THRESHOLD_USD).expect("constant"))
}

/// The balances table: perp rows, spot and outcome rows by USD value, and their total.
pub fn get_balances(
    account: &AccountState,
    dexes: &[Dex],
    dexes_loading: bool,
    hide_small: bool,
    outcomes: Option<&OutcomeInfos>,
) -> Balances {
    let account = match account {
        AccountState::Loading => return Balances::Loading,
        AccountState::Error => return Balances::Error,
        AccountState::Ready(account) => account,
    };
    let Some(perp) = perp_rows(account, dexes, dexes_loading) else {
        return Balances::Loading;
    };
    let spot = spot_rows(account, outcomes);
    let total_usd = sum_usd(perp.iter().chain(&spot)).to_fixed();
    let is_empty = perp.is_empty() && spot.is_empty();
    Balances::Ready {
        perp: perp
            .into_iter()
            .filter(|row| is_visible(row, hide_small))
            .collect(),
        spot: spot
            .into_iter()
            .filter(|row| is_visible(row, hide_small))
            .collect(),
        total_usd,
        is_empty,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OverviewPlace {
    Perps,
    Dex { name: String },
    Spot,
    Unified,
    Portfolio,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountNotice {
    Shared,
    Unknown,
    Legacy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerMetrics {
    pub equity: String,
    pub account_value: String,
    pub balance: String,
    pub unrealized_pnl: String,
    pub margin_ratio: String,
    pub cross_leverage: String,
    pub maintenance_margin: String,
    pub margin_used: String,
    pub raw_usd: String,
    pub available: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PerpsOverview {
    Ledger {
        place: OverviewPlace,
        token: QuoteToken,
        notice: Option<AccountNotice>,
        metrics: LedgerMetrics,
    },
    Spot {
        place: OverviewPlace,
        token: QuoteToken,
        notice: Option<AccountNotice>,
        total: String,
        available: Option<String>,
    },
}

#[expect(
    clippy::large_enum_variant,
    reason = "short-lived values; boxing adds noise for no measured gain"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AccountSummary {
    Pending,
    #[serde(rename_all = "camelCase")]
    Ready {
        spot_equity: String,
        perps_equity: Option<String>,
        perps: PerpsOverview,
    },
}

fn main_token() -> QuoteToken {
    QuoteToken {
        name: DEFAULT_QUOTE_TOKEN.into(),
        display_name: DEFAULT_QUOTE_TOKEN.into(),
        token_id: None,
    }
}

fn notice(mode: &AccountMode) -> Option<AccountNotice> {
    match mode {
        AccountMode::Standard { .. } => None,
        AccountMode::LegacyDexAbstraction => Some(AccountNotice::Legacy),
        AccountMode::Unified | AccountMode::Portfolio => Some(AccountNotice::Shared),
        AccountMode::Unknown { .. } => Some(AccountNotice::Unknown),
    }
}

fn shared_place(mode: &SharedMode) -> OverviewPlace {
    match mode {
        SharedMode::Unified => OverviewPlace::Unified,
        SharedMode::Portfolio => OverviewPlace::Portfolio,
        SharedMode::Unknown(_) => OverviewPlace::Unknown,
    }
}

/// Margin figures of one dex ledger; a missing ledger reads as all zeros.
///
/// The TS divides by `accountValue` only when it is positive, so no division can fail here.
fn ledger_metrics(state: Option<&ClearinghouseState>) -> LedgerMetrics {
    let field = |read: fn(&ClearinghouseState) -> &str| Big::safe_opt(state.map(read));
    let account_value = field(|s| &s.cross_margin_summary.account_value);
    let maintenance_margin = field(|s| &s.cross_maintenance_margin_used);
    let unrealized_pnl = state.map_or_else(Big::zero, |state| {
        state
            .asset_positions
            .iter()
            .fold(Big::zero(), |sum, entry| {
                sum.plus(&Big::safe(&entry.position.unrealized_pnl))
            })
    });
    let has_value = account_value.gt(&Big::zero());
    let ratio = |numerator: Big| {
        if has_value {
            numerator
                .div(&account_value)
                .expect("positive divisor")
                .to_fixed()
        } else {
            "0".into()
        }
    };
    LedgerMetrics {
        equity: field(|s| &s.margin_summary.account_value).to_fixed(),
        account_value: account_value.to_fixed(),
        balance: account_value.minus(&unrealized_pnl).to_fixed(),
        unrealized_pnl: unrealized_pnl.to_fixed(),
        margin_ratio: ratio(maintenance_margin.clone()),
        cross_leverage: ratio(field(|s| &s.cross_margin_summary.total_ntl_pos).abs()),
        maintenance_margin: maintenance_margin.to_fixed(),
        margin_used: field(|s| &s.margin_summary.total_margin_used).to_fixed(),
        raw_usd: field(|s| &s.margin_summary.total_raw_usd).to_fixed(),
        available: field(|s| &s.withdrawable).to_fixed(),
    }
}

fn spot_overview(
    account: &ReadyAccount,
    place: OverviewPlace,
    token: QuoteToken,
    notice: Option<AccountNotice>,
) -> PerpsOverview {
    let total = account
        .spot
        .balances
        .iter()
        .find(|balance| balance.coin == token.name)
        .map_or_else(|| "0".into(), |balance| balance.total.clone());
    let available = get_spot_available(account, &token.name);
    PerpsOverview::Spot {
        place,
        token,
        notice,
        total,
        available,
    }
}

fn perps_overview(account: &ReadyAccount, market: Option<&Market>) -> PerpsOverview {
    let notice = notice(&account.mode());
    let perp_market = market.filter(|market| market.perp().is_some());
    let collateral = perp_market
        .and_then(Market::perp)
        .map(|perp| perp.dex.collateral_token.clone());
    match &account.ledger {
        Ledger::SpotOnly { mode, .. } => spot_overview(
            account,
            shared_place(mode),
            collateral.unwrap_or_else(main_token),
            notice,
        ),
        Ledger::PerDex { .. } => {
            let main = account.dex(MAIN_DEX);
            let (Some(market), Some(token)) = (perp_market, collateral) else {
                return PerpsOverview::Ledger {
                    place: OverviewPlace::Perps,
                    token: main_token(),
                    notice,
                    metrics: ledger_metrics(main),
                };
            };
            match get_collateral_source(account, market) {
                CollateralSource::Dex { dex } => {
                    let place = if dex.name == MAIN_DEX {
                        OverviewPlace::Perps
                    } else {
                        OverviewPlace::Dex {
                            name: dex.name.clone(),
                        }
                    };
                    PerpsOverview::Ledger {
                        place,
                        token,
                        notice,
                        metrics: ledger_metrics(account.dex(&dex.name)),
                    }
                }
                CollateralSource::MainVia { .. } => PerpsOverview::Ledger {
                    place: OverviewPlace::Perps,
                    token,
                    notice,
                    metrics: ledger_metrics(main),
                },
                CollateralSource::Spot { .. } | CollateralSource::ExchangeOnly { .. } => {
                    spot_overview(account, OverviewPlace::Spot, token, notice)
                }
            }
        }
    }
}

fn perps_equity(account: &ReadyAccount) -> Option<String> {
    match &account.ledger {
        Ledger::SpotOnly { .. } => None,
        Ledger::PerDex { dexes, .. } => Some(
            dexes
                .iter()
                .fold(Big::zero(), |sum, (_, state)| {
                    sum.plus(&Big::safe(&state.margin_summary.account_value))
                })
                .to_fixed(),
        ),
    }
}

/// Spot and perps equity plus the ledger the selected market trades from.
pub fn get_account_summary(account: &AccountState, market: Option<&Market>) -> AccountSummary {
    let AccountState::Ready(account) = account else {
        return AccountSummary::Pending;
    };
    AccountSummary::Ready {
        spot_equity: sum_usd(&spot_rows(account, None)).to_fixed(),
        perps_equity: perps_equity(account),
        perps: perps_overview(account, market),
    }
}
