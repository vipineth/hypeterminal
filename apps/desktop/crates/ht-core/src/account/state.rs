//! Which ledger an account trades from, and what it can spend. Port of
//! `apps/terminal/src/domain/trade/account-mode.ts`.

use serde::Serialize;

use crate::big::Big;
use crate::market::{DEFAULT_QUOTE_TOKEN, Dex, Market, QuoteToken};
use crate::order_format::Side;
use crate::wire_account::{
    ActiveAssetData, AssetPosition, ClearinghouseState, SpotClearinghouseState,
};

pub(crate) const MAIN_DEX: &str = "";

/// How Hyperliquid books an account's margin, from `userAbstraction` and webData3's
/// `dexAbstractionEnabled`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AccountMode {
    /// One ledger per perp dex plus spot.
    Standard {
        raw: StandardRaw,
    },
    Unified,
    Portfolio,
    LegacyDexAbstraction,
    Unknown {
        raw: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StandardRaw {
    Default,
    Disabled,
}

/// The modes that keep a ledger per perp dex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerDexMode {
    Standard(StandardRaw),
    LegacyDexAbstraction,
}

/// The modes where spot is the one shared ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedMode {
    Unified,
    Portfolio,
    Unknown(String),
}

impl From<PerDexMode> for AccountMode {
    fn from(mode: PerDexMode) -> Self {
        match mode {
            PerDexMode::Standard(raw) => Self::Standard { raw },
            PerDexMode::LegacyDexAbstraction => Self::LegacyDexAbstraction,
        }
    }
}

impl From<SharedMode> for AccountMode {
    fn from(mode: SharedMode) -> Self {
        match mode {
            SharedMode::Unified => Self::Unified,
            SharedMode::Portfolio => Self::Portfolio,
            SharedMode::Unknown(raw) => Self::Unknown { raw },
        }
    }
}

pub fn parse_account_mode(
    abstraction: Option<&str>,
    dex_abstraction_enabled: Option<bool>,
) -> AccountMode {
    match abstraction {
        Some("unifiedAccount") => AccountMode::Unified,
        Some("portfolioMargin") => AccountMode::Portfolio,
        Some("dexAbstraction") => AccountMode::LegacyDexAbstraction,
        None | Some("default" | "disabled") => {
            if dex_abstraction_enabled == Some(true) {
                return AccountMode::LegacyDexAbstraction;
            }
            let raw = if abstraction == Some("disabled") {
                StandardRaw::Disabled
            } else {
                StandardRaw::Default
            };
            AccountMode::Standard { raw }
        }
        Some(other) => AccountMode::Unknown {
            raw: other.to_owned(),
        },
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "short-lived values; boxing adds noise for no measured gain"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountState {
    Loading,
    Error,
    Ready(ReadyAccount),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyAccount {
    pub user: String,
    pub spot_current: bool,
    pub perp_current: bool,
    pub spot: SpotClearinghouseState,
    pub ledger: Ledger,
}

/// Entries keep the order the feed sent them in; a repeated dex keeps its first position and its
/// last state, like `new Map(entries)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ledger {
    PerDex {
        mode: PerDexMode,
        dexes: Vec<(String, ClearinghouseState)>,
    },
    SpotOnly {
        mode: SharedMode,
        positions: Vec<(String, Vec<AssetPosition>)>,
    },
}

impl ReadyAccount {
    pub fn mode(&self) -> AccountMode {
        match &self.ledger {
            Ledger::PerDex { mode, .. } => (*mode).into(),
            Ledger::SpotOnly { mode, .. } => mode.clone().into(),
        }
    }

    /// The perp dex ledgers; empty when spot is the only ledger.
    pub fn dexes(&self) -> &[(String, ClearinghouseState)] {
        match &self.ledger {
            Ledger::PerDex { dexes, .. } => dexes,
            Ledger::SpotOnly { .. } => &[],
        }
    }

    pub fn dex(&self, name: &str) -> Option<&ClearinghouseState> {
        lookup(self.dexes(), name)
    }

    fn is_per_dex(&self) -> bool {
        matches!(self.ledger, Ledger::PerDex { .. })
    }
}

pub(crate) fn lookup<'a, T>(entries: &'a [(String, T)], name: &str) -> Option<&'a T> {
    entries
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn dedupe<T>(entries: Vec<(String, T)>) -> Vec<(String, T)> {
    let mut out: Vec<(String, T)> = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        match out.iter_mut().find(|(seen, _)| *seen == key) {
            Some(slot) => slot.1 = value,
            None => out.push((key, value)),
        }
    }
    out
}

pub struct AccountStreams {
    pub user: String,
    pub mode: AccountMode,
    pub spot_current: bool,
    pub perp_current: bool,
    pub clearinghouse_states: Vec<(String, ClearinghouseState)>,
    pub spot: SpotClearinghouseState,
}

pub fn build_account_state(streams: AccountStreams) -> ReadyAccount {
    let AccountStreams {
        user,
        mode,
        spot_current,
        perp_current,
        clearinghouse_states,
        spot,
    } = streams;
    let per_dex = |mode| Ledger::PerDex {
        mode,
        dexes: dedupe(clearinghouse_states.clone()),
    };
    let shared = |mode| Ledger::SpotOnly {
        mode,
        positions: dedupe(
            clearinghouse_states
                .iter()
                .map(|(dex, state)| (dex.clone(), state.asset_positions.clone()))
                .collect(),
        ),
    };
    let ledger = match mode {
        AccountMode::Standard { raw } => per_dex(PerDexMode::Standard(raw)),
        AccountMode::LegacyDexAbstraction => per_dex(PerDexMode::LegacyDexAbstraction),
        AccountMode::Unified => shared(SharedMode::Unified),
        AccountMode::Portfolio => shared(SharedMode::Portfolio),
        AccountMode::Unknown { raw } => shared(SharedMode::Unknown(raw)),
    };
    ReadyAccount {
        user,
        spot_current,
        perp_current,
        spot,
        ledger,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CollateralSource {
    Dex {
        dex: Dex,
    },
    /// A USDC builder dex funded from the main dex (legacy dex abstraction).
    MainVia {
        dex: Dex,
    },
    Spot {
        token: QuoteToken,
    },
    /// Collateral the exchange tracks but does not expose.
    ExchangeOnly {
        token: QuoteToken,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FundsPlace {
    Perp,
    Spot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Elsewhere {
    pub place: FundsPlace,
    pub amount: String,
}

/// The market's dex is empty but funds sit elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DexEmpty {
    pub dex: Dex,
    pub token: QuoteToken,
    pub elsewhere: Vec<Elsewhere>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shortfall {
    DexEmpty(DexEmpty),
    InUse { token: QuoteToken },
    NoFunds { token: QuoteToken },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuoteCheck {
    Live(ActiveAssetData),
    Waiting,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PendingReason {
    Account,
    Quote,
}

#[expect(
    clippy::large_enum_variant,
    reason = "short-lived values; boxing adds noise for no measured gain"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Collateral {
    Pending {
        reason: PendingReason,
    },
    Unavailable,
    #[serde(rename_all = "camelCase")]
    Ready {
        source: CollateralSource,
        token: QuoteToken,
        available: String,
        max_size: Option<String>,
        shortfall: Option<Shortfall>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum TransferLimit {
    Pending,
    /// Shared-ledger accounts: the exchange checks the amount, the app cannot.
    UnverifiedTransferLimit,
    Ready {
        amount: String,
    },
}

/// The main USDC moves. `TransferRoute` in the TS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainTransfer {
    PerpToSpot,
    SpotToPerp,
    Withdraw,
}

fn positive_or_zero(amount: &Big) -> String {
    if amount.gt(&Big::zero()) {
        amount.to_fixed()
    } else {
        "0".into()
    }
}

/// What a spot token can still spend. `None` while a shared ledger has not reported it.
///
/// The TS parses `hold` with `new Big`, which throws on a malformed or padded string; here it
/// reads like every other amount, trimmed and zero when malformed.
pub fn get_spot_available(account: &ReadyAccount, token_name: &str) -> Option<String> {
    let Some(balance) = account.spot.balances.iter().find(|b| b.coin == token_name) else {
        return Some("0".into());
    };
    let unheld = Big::safe(&balance.total).minus(&Big::safe(&balance.hold));
    if account.is_per_dex() {
        return Some(positive_or_zero(&unheld));
    }
    let after_maintenance = account.spot.token_to_available_after_maintenance.as_ref()?;
    let listed = balance.token.and_then(|token| {
        after_maintenance
            .iter()
            .find(|(index, _)| *index == token)
            .map(|(_, amount)| amount)
    });
    Some(positive_or_zero(
        &listed.map_or(unheld, |amount| Big::safe(amount)),
    ))
}

fn spot_total<'a>(spot: &'a SpotClearinghouseState, token_name: &str) -> &'a str {
    spot.balances
        .iter()
        .find(|b| b.coin == token_name)
        .map_or("0", |b| b.total.as_str())
}

pub fn get_collateral_source(account: &ReadyAccount, market: &Market) -> CollateralSource {
    let perp = match market {
        Market::Perp(perp) | Market::BuilderPerp(perp) => perp,
        Market::Spot(spot) => {
            return CollateralSource::Spot {
                token: spot.quote.quote(),
            };
        }
        Market::Outcome(outcome) => {
            return CollateralSource::Spot {
                token: outcome.quote.clone(),
            };
        }
    };
    let token = perp.dex.collateral_token.clone();
    match account.mode() {
        AccountMode::Standard { .. } => CollateralSource::Dex {
            dex: perp.dex.clone(),
        },
        AccountMode::LegacyDexAbstraction => {
            if matches!(market, Market::Perp(_)) {
                CollateralSource::Dex {
                    dex: perp.dex.clone(),
                }
            } else if token.name == DEFAULT_QUOTE_TOKEN {
                CollateralSource::MainVia {
                    dex: perp.dex.clone(),
                }
            } else {
                CollateralSource::Spot { token }
            }
        }
        AccountMode::Unified => CollateralSource::Spot { token },
        AccountMode::Portfolio | AccountMode::Unknown { .. } => {
            CollateralSource::ExchangeOnly { token }
        }
    }
}

fn ledger_for<'a>(
    account: &'a ReadyAccount,
    source: &CollateralSource,
) -> Option<&'a ClearinghouseState> {
    match source {
        CollateralSource::Dex { dex } => account.dex(&dex.name),
        CollateralSource::MainVia { .. } => account.dex(MAIN_DEX),
        _ => None,
    }
}

fn account_value(ledger: Option<&ClearinghouseState>) -> Big {
    Big::safe_opt(ledger.map(|state| state.margin_summary.account_value.as_str()))
}

fn get_elsewhere(account: &ReadyAccount, dex: &Dex, token: &QuoteToken) -> Vec<Elsewhere> {
    let mut elsewhere = Vec::new();
    if account.is_per_dex() && dex.name != MAIN_DEX && token.name == DEFAULT_QUOTE_TOKEN {
        let main = account
            .dex(MAIN_DEX)
            .map_or("0", |state| state.withdrawable.as_str());
        if Big::safe(main).gt(&Big::zero()) {
            elsewhere.push(Elsewhere {
                place: FundsPlace::Perp,
                amount: main.to_owned(),
            });
        }
    }
    if let Some(spot) = get_spot_available(account, &token.name)
        && Big::safe(&spot).gt(&Big::zero())
    {
        elsewhere.push(Elsewhere {
            place: FundsPlace::Spot,
            amount: spot,
        });
    }
    elsewhere
}

fn get_shortfall(
    account: &ReadyAccount,
    source: &CollateralSource,
    token: &QuoteToken,
) -> Shortfall {
    let ledger = ledger_for(account, source);
    if let CollateralSource::Dex { dex } = source
        && !account_value(ledger).gt(&Big::zero())
    {
        let elsewhere = get_elsewhere(account, dex, token);
        if !elsewhere.is_empty() {
            return Shortfall::DexEmpty(DexEmpty {
                dex: dex.clone(),
                token: token.clone(),
                elsewhere,
            });
        }
        return Shortfall::NoFunds {
            token: token.clone(),
        };
    }
    let funded = match ledger {
        Some(_) => account_value(ledger).gt(&Big::zero()),
        None => Big::safe(spot_total(&account.spot, &token.name)).gt(&Big::zero()),
    };
    if funded {
        Shortfall::InUse {
            token: token.clone(),
        }
    } else {
        Shortfall::NoFunds {
            token: token.clone(),
        }
    }
}

fn is_quote_for<'a>(
    check: &'a QuoteCheck,
    account: &ReadyAccount,
    market: &Market,
) -> Option<&'a ActiveAssetData> {
    match check {
        QuoteCheck::Live(quote)
            if quote.user.to_lowercase() == account.user.to_lowercase()
                && quote.coin == market.name() =>
        {
            Some(quote)
        }
        _ => None,
    }
}

/// What an order on `market` can spend, and why not when it cannot.
pub fn get_trade_collateral(
    account: &AccountState,
    market: &Market,
    side: Side,
    quote: &QuoteCheck,
) -> Collateral {
    let account = match account {
        AccountState::Error => return Collateral::Unavailable,
        AccountState::Loading => {
            return Collateral::Pending {
                reason: PendingReason::Account,
            };
        }
        AccountState::Ready(account) => account,
    };
    let source = get_collateral_source(account, market);

    if let Market::Spot(spot) = market {
        let token = match side {
            Side::Buy => spot.quote.quote(),
            Side::Sell => spot.base.quote(),
        };
        let TransferLimit::Ready { amount: available } = get_spot_limit(account, &token.name)
        else {
            return Collateral::Pending {
                reason: PendingReason::Account,
            };
        };
        let source = CollateralSource::Spot {
            token: token.clone(),
        };
        let shortfall = (!Big::safe(&available).gt(&Big::zero()))
            .then(|| get_shortfall(account, &source, &token));
        return Collateral::Ready {
            source,
            token,
            available,
            max_size: None,
            shortfall,
        };
    }

    let Some(perp) = market.perp() else {
        return Collateral::Unavailable;
    };
    if *quote == QuoteCheck::Unavailable {
        return Collateral::Unavailable;
    }
    let Some(quote) = is_quote_for(quote, account, market) else {
        return Collateral::Pending {
            reason: PendingReason::Quote,
        };
    };
    let side_index = match side {
        Side::Buy => 0,
        Side::Sell => 1,
    };
    let available = quote.available_to_trade[side_index].clone();
    let max_size = Some(quote.max_trade_szs[side_index].clone());
    let token = perp.dex.collateral_token.clone();
    let shortfall =
        (!Big::safe(&available).gt(&Big::zero())).then(|| get_shortfall(account, &source, &token));
    Collateral::Ready {
        source,
        token,
        available,
        max_size,
        shortfall,
    }
}

pub fn get_spot_limit(account: &ReadyAccount, token_name: &str) -> TransferLimit {
    if !account.spot_current {
        return TransferLimit::Pending;
    }
    match get_spot_available(account, token_name) {
        Some(amount) => TransferLimit::Ready { amount },
        None => TransferLimit::Pending,
    }
}

pub fn get_transfer_limit(account: &AccountState, route: MainTransfer) -> TransferLimit {
    let AccountState::Ready(account) = account else {
        return TransferLimit::Pending;
    };
    if !account.is_per_dex() {
        if route == MainTransfer::Withdraw {
            return get_spot_limit(account, DEFAULT_QUOTE_TOKEN);
        }
        if !account.spot_current || !account.perp_current {
            return TransferLimit::Pending;
        }
        return TransferLimit::UnverifiedTransferLimit;
    }
    if route == MainTransfer::SpotToPerp {
        return get_spot_limit(account, DEFAULT_QUOTE_TOKEN);
    }
    if !account.perp_current {
        return TransferLimit::Pending;
    }
    TransferLimit::Ready {
        amount: account
            .dex(MAIN_DEX)
            .map_or_else(|| "0".into(), |state| state.withdrawable.clone()),
    }
}

/// Whether a shortfall blocks the order form; an empty dex only asks for a transfer.
pub fn locks_order_entry(shortfall: Option<&Shortfall>) -> bool {
    shortfall.is_some_and(|shortfall| !matches!(shortfall, Shortfall::DexEmpty(_)))
}
