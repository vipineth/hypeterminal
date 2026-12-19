//! Moving collateral between spot and perp dexes. Port of
//! `apps/terminal/src/domain/trade/dex-transfer.ts`.

use std::collections::HashSet;

use serde::Serialize;

use super::state::{
    AccountState, DexEmpty, FundsPlace, Ledger, MAIN_DEX, TransferLimit, get_spot_limit,
};
use crate::big::{Big, InvalidNumber, Rounding};
use crate::market::{Dex, Market, QuoteToken};
use crate::order_format::Side;
use crate::wire_account::ClearinghouseState;

const SPOT_DEX: &str = "spot";
/// The share of open notional a builder dex keeps when withdrawing (10%).
const MIN_LEFT_IN_DEX_OF_NOTIONAL: &str = "0.1";

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Venue {
    Spot,
    /// `dex` is empty for the main dex.
    Perp {
        dex: String,
    },
}

impl Venue {
    pub fn main_perp() -> Self {
        Self::Perp {
            dex: MAIN_DEX.into(),
        }
    }

    pub fn dex(name: &str) -> Self {
        Self::Perp { dex: name.into() }
    }

    /// The `sourceDex`/`destinationDex` string of a `sendAsset` action.
    pub fn wire_dex(&self) -> &str {
        match self {
            Self::Spot => SPOT_DEX,
            Self::Perp { dex } => dex,
        }
    }

    pub fn is_builder(&self) -> bool {
        matches!(self, Self::Perp { dex } if dex != MAIN_DEX)
    }

    pub fn same(&self, other: &Self) -> bool {
        self.wire_dex() == other.wire_dex()
    }
}

/// `TransferRoute` in the TS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VenueRoute {
    pub from: Venue,
    pub to: Venue,
}

enum VenueToken {
    Any,
    Token(QuoteToken),
    Unknown,
}

fn venue_token(venue: &Venue, dexes: &[Dex], usdc: &QuoteToken) -> VenueToken {
    match venue {
        Venue::Spot => VenueToken::Any,
        Venue::Perp { dex } if dex == MAIN_DEX => VenueToken::Token(usdc.clone()),
        Venue::Perp { dex } => dexes
            .iter()
            .find(|entry| entry.name == *dex)
            .map_or(VenueToken::Unknown, |entry| {
                VenueToken::Token(entry.collateral_token.clone())
            }),
    }
}

/// The one token a route can move, if any.
pub fn get_route_token(route: &VenueRoute, dexes: &[Dex], usdc: &QuoteToken) -> Option<QuoteToken> {
    if route.from.same(&route.to) {
        return None;
    }
    match (
        venue_token(&route.from, dexes, usdc),
        venue_token(&route.to, dexes, usdc),
    ) {
        (VenueToken::Unknown, _)
        | (_, VenueToken::Unknown)
        | (VenueToken::Any, VenueToken::Any) => None,
        (VenueToken::Any, VenueToken::Token(to)) => Some(to),
        (VenueToken::Token(from), VenueToken::Any) => Some(from),
        (VenueToken::Token(from), VenueToken::Token(to)) => (from.name == to.name).then_some(from),
    }
}

/// What a builder dex lets go: account value less the larger of margin in use and 10% of open
/// notional, capped by `withdrawable`.
pub fn get_dex_withdraw_cap(state: &ClearinghouseState) -> String {
    let summary = &state.margin_summary;
    let initial_margin = Big::safe(&summary.total_margin_used);
    let notional_floor = Big::safe(&summary.total_ntl_pos)
        .times(&Big::parse(MIN_LEFT_IN_DEX_OF_NOTIONAL).expect("constant"));
    let left_behind = if initial_margin.gt(&notional_floor) {
        initial_margin
    } else {
        notional_floor
    };
    let by_floor = Big::safe(&summary.account_value).minus(&left_behind);
    let withdrawable = Big::safe(&state.withdrawable);
    let cap = if by_floor.lt(&withdrawable) {
        by_floor
    } else {
        withdrawable
    };
    if cap.gt(&Big::zero()) {
        cap.to_fixed()
    } else {
        "0".into()
    }
}

pub fn get_venue_limit(account: &AccountState, venue: &Venue, token: &QuoteToken) -> TransferLimit {
    let AccountState::Ready(account) = account else {
        return TransferLimit::Pending;
    };
    if let Ledger::SpotOnly { .. } = account.ledger {
        return TransferLimit::UnverifiedTransferLimit;
    }
    let Venue::Perp { dex } = venue else {
        return get_spot_limit(account, &token.name);
    };
    if !account.perp_current {
        return TransferLimit::Pending;
    }
    let Some(state) = account.dex(dex) else {
        return TransferLimit::Ready { amount: "0".into() };
    };
    let amount = if dex == MAIN_DEX {
        state.withdrawable.clone()
    } else {
        get_dex_withdraw_cap(state)
    };
    TransferLimit::Ready { amount }
}

/// The params of a `sendAsset` action moving `amount` of `token` along `route` for `user`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendAssetParams {
    pub destination: String,
    pub source_dex: String,
    pub destination_dex: String,
    /// `NAME:tokenId`.
    pub token: String,
    pub amount: String,
}

pub fn build_send_asset(
    user: &str,
    route: &VenueRoute,
    token: &QuoteToken,
    amount: &str,
) -> Option<SendAssetParams> {
    let token_id = token.token_id.as_ref()?;
    Some(SendAssetParams {
        destination: user.into(),
        source_dex: route.from.wire_dex().into(),
        destination_dex: route.to.wire_dex().into(),
        token: format!("{}:{token_id}", token.name),
        amount: amount.into(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FundDexPlan {
    pub route: VenueRoute,
    /// Empty when the need is not positive.
    pub amount: String,
}

/// Fills an empty dex from the richest place holding its token: `need` rounded up to
/// `decimals`, capped by what is there. `need` is a JS number; `Err` where the TS throws
/// (an infinite need).
pub fn get_fund_dex_plan(
    shortfall: &DexEmpty,
    need: f64,
    decimals: u32,
) -> Result<FundDexPlan, InvalidNumber> {
    let mut sorted: Vec<_> = shortfall.elsewhere.iter().collect();
    sorted.sort_by(|a, b| Big::safe(&b.amount).cmp(&Big::safe(&a.amount)));
    let richest = sorted.first();
    let from = match richest.map(|entry| entry.place) {
        Some(FundsPlace::Perp) => Venue::main_perp(),
        _ => Venue::Spot,
    };
    let route = VenueRoute {
        from,
        to: Venue::dex(&shortfall.dex.name),
    };
    if need.is_nan() || need <= 0.0 {
        return Ok(FundDexPlan {
            route,
            amount: String::new(),
        });
    }
    let rounded = Big::from_f64(need)?.round(i64::from(decimals), Rounding::Up);
    let have = Big::safe_opt(richest.map(|entry| entry.amount.as_str()));
    let amount = if rounded.gt(&have) { have } else { rounded };
    Ok(FundDexPlan {
        route,
        amount: amount.to_fixed(),
    })
}

/// The venues a transfer picker offers: main perp, spot, then builder dexes that are pinned by
/// the route, funded, or tradable, funded ones first.
pub fn get_transfer_venues(
    account: &AccountState,
    dexes: &[Dex],
    tradable_dexes: &HashSet<String>,
    route: &VenueRoute,
) -> Vec<Venue> {
    let pinned = [route.from.wire_dex(), route.to.wire_dex()];
    let mut funded: HashSet<&str> = HashSet::new();
    if let AccountState::Ready(account) = account {
        for (name, state) in account.dexes() {
            if Big::safe(&state.margin_summary.account_value).gt(&Big::zero()) {
                funded.insert(name);
            }
        }
    }
    let mut builders: Vec<&Dex> = dexes
        .iter()
        .filter(|dex| {
            dex.name != MAIN_DEX
                && (pinned.contains(&dex.name.as_str())
                    || funded.contains(dex.name.as_str())
                    || tradable_dexes.contains(&dex.name))
        })
        .collect();
    builders.sort_by(|a, b| {
        funded
            .contains(b.name.as_str())
            .cmp(&funded.contains(a.name.as_str()))
            .then(a.index.cmp(&b.index))
    });
    [Venue::main_perp(), Venue::Spot]
        .into_iter()
        .chain(builders.into_iter().map(|dex| Venue::dex(&dex.name)))
        .collect()
}

/// Builder dexes with at least one listed market.
pub fn get_tradable_dexes<'a>(listed: impl IntoIterator<Item = &'a Market>) -> HashSet<String> {
    listed
        .into_iter()
        .filter_map(|market| match market {
            Market::BuilderPerp(perp) => Some(perp.dex.name.clone()),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FundingLeg {
    pub side: Side,
    pub size: String,
    pub price: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FundingOrder {
    pub legs: Vec<FundingLeg>,
    pub mark_px: String,
    pub leverage: f64,
    pub fee_rate: f64,
}

fn leg_need(leg: &FundingLeg, mark: &Big, leverage: &Big, fee_rate: &Big) -> Option<Big> {
    let sz = Big::safe(&leg.size);
    let px = Big::safe(&leg.price);
    let margin_price = if px.gt(mark) { &px } else { mark };
    let adverse = match leg.side {
        Side::Buy => px.minus(mark),
        Side::Sell => mark.minus(&px),
    };
    let immediate_loss = if adverse.gt(&Big::zero()) {
        sz.times(&adverse)
    } else {
        Big::zero()
    };
    Some(
        sz.times(margin_price)
            .div(leverage)?
            .plus(&immediate_loss)
            .plus(&sz.times(&px).times(fee_rate)),
    )
}

/// Margin, adverse fill and fees an order needs on its dex. `Err` where the TS throws (an
/// infinite leverage or a non-finite fee rate).
pub fn get_funding_need(order: &FundingOrder) -> Result<f64, InvalidNumber> {
    let mark = Big::safe(&order.mark_px);
    if order.leverage.is_nan() || order.leverage <= 0.0 || !mark.gt(&Big::zero()) {
        return Ok(0.0);
    }
    let mut need = Big::zero();
    for leg in &order.legs {
        let leverage = Big::from_f64(order.leverage)?;
        let fee_rate = Big::from_f64(order.fee_rate)?;
        need = need.plus(&leg_need(leg, &mark, &leverage, &fee_rate).ok_or(InvalidNumber)?);
    }
    Ok(need.to_number())
}
