//! The market model: every tradable perp, builder perp, spot pair and outcome side, parsed from
//! the info API's meta responses. Port of `apps/terminal/src/domain/market/model.ts`.

mod event;
mod js;
mod outcome;
mod tokens;

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::str::FromStr;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

pub use event::{
    OutcomeEvent, PriceCondition, RateMove, parse_outcome_description, parse_outcome_event,
};
pub use outcome::{OUTCOME_SIDE_SLOTS, OutcomeCoin, outcome_side_name, parse_outcome_coin};
pub use tokens::{
    DEFAULT_QUOTE_TOKEN, IconKind, TOKEN_ICON_BASE_URL, icon_url, token_display_names,
    underlying_asset,
};

use crate::wire;

pub const HL_PERP_PRICE_MAX_DECIMALS: u32 = 6;
pub const HL_SPOT_PRICE_MAX_DECIMALS: u32 = 8;
pub const OUTCOME_PRICE_DECIMALS: u32 = 5;
pub const OUTCOME_SIZE_DECIMALS: u32 = 0;

pub const BUILDER_DEX_SEPARATOR: &str = ":";
pub const PERP_MARKET_NAME_SEPARATOR: &str = "-";
pub const SPOT_MARKET_NAME_SEPARATOR: &str = "/";

const SPOT_ASSET_ID_BASE: u64 = 10_000;
const BUILDER_PERP_ASSET_ID_BASE: u64 = 100_000;
const BUILDER_PERP_SLOTS_PER_DEX: u64 = 10_000;
const OUTCOME_ASSET_ID_BASE: u64 = 100_000_000;
const NAMED_SPOT_PAIR_INDEX: &[(&str, u32)] = &[("PURR/USDC", 0)];
const USDC_TOKEN_INDEX: u32 = 0;

/// The `a` field of an order. Minted only by the market model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct AssetId(u64);

impl AssetId {
    pub const fn get(self) -> u64 {
        self.0
    }

    /// `None` past `u64`, which only a malformed coin name reaches.
    fn outcome(encoding: u64) -> Option<Self> {
        OUTCOME_ASSET_ID_BASE.checked_add(encoding).map(Self)
    }
}

/// Everything the model is parsed from. Spot and outcome meta are optional so perps can render
/// before they arrive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaPayloads {
    pub perp_dexs: wire::PerpDexs,
    pub all_perp_metas: Vec<wire::PerpMeta>,
    pub spot_meta: Option<wire::SpotMeta>,
    pub outcome_meta: Option<wire::OutcomeMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteToken {
    pub name: String,
    pub display_name: String,
    pub token_id: Option<String>,
}

impl QuoteToken {
    fn usdc() -> Self {
        Self {
            name: DEFAULT_QUOTE_TOKEN.to_owned(),
            display_name: DEFAULT_QUOTE_TOKEN.to_owned(),
            token_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotToken {
    pub name: String,
    pub sz_decimals: u32,
    pub wei_decimals: i32,
    pub index: u32,
    pub token_id: String,
    pub is_canonical: bool,
    pub evm_contract: Option<wire::EvmContract>,
    pub full_name: Option<String>,
    pub deployer_trading_fee_share: String,
    pub deployer_label: Option<String>,
    pub display_name: String,
    pub icon_url: String,
    /// Decimals of the token on HyperEVM: `weiDecimals + evm_extra_wei_decimals`.
    pub transfer_decimals: i32,
    pub is_wrapped: bool,
}

impl SpotToken {
    pub fn quote(&self) -> QuoteToken {
        QuoteToken {
            name: self.name.clone(),
            display_name: self.display_name.clone(),
            token_id: Some(self.token_id.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dex {
    /// Empty for the main dex.
    pub name: String,
    pub index: u32,
    pub collateral_token: QuoteToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MarginMode {
    NoCross,
    StrictIsolated,
}

/// A main-dex perp or a builder-deployed perp; `Market` tells them apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerpMarket {
    pub name: String,
    pub asset_id: AssetId,
    pub sz_decimals: u32,
    pub quote: QuoteToken,
    pub short_name: String,
    pub pair_name: String,
    pub icon_url: String,
    pub ctx_index: u32,
    pub dex: Dex,
    pub max_leverage: u32,
    /// `None` means cross margin is allowed.
    pub margin_mode: Option<MarginMode>,
    pub is_delisted: bool,
    #[serde(with = "rust_decimal::serde::float_option")]
    pub deployer_fee_scale: Option<Decimal>,
    pub growth_mode: bool,
}

impl PerpMarket {
    pub fn cross_allowed(&self) -> bool {
        self.margin_mode.is_none()
    }
}

/// Spot pairs are never delisted in the model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotMarket {
    pub name: String,
    pub asset_id: AssetId,
    pub sz_decimals: u32,
    pub short_name: String,
    pub pair_name: String,
    pub icon_url: String,
    pub ctx_index: u32,
    pub base: SpotToken,
    pub quote: SpotToken,
    pub is_canonical: bool,
}

/// One side of an outcome. Sizes are whole contracts and prices have five decimals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeMarket {
    pub name: String,
    pub asset_id: AssetId,
    pub quote: QuoteToken,
    pub outcome: u32,
    pub side: u32,
    pub side_name: String,
    pub question: Option<u32>,
    pub event: OutcomeEvent,
    pub question_event: Option<OutcomeEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MarketKind {
    Perp,
    BuilderPerp,
    Spot,
    Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Market {
    Perp(PerpMarket),
    BuilderPerp(PerpMarket),
    Spot(SpotMarket),
    Outcome(OutcomeMarket),
}

impl Market {
    pub fn kind(&self) -> MarketKind {
        match self {
            Self::Perp(_) => MarketKind::Perp,
            Self::BuilderPerp(_) => MarketKind::BuilderPerp,
            Self::Spot(_) => MarketKind::Spot,
            Self::Outcome(_) => MarketKind::Outcome,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Perp(m) | Self::BuilderPerp(m) => &m.name,
            Self::Spot(m) => &m.name,
            Self::Outcome(m) => &m.name,
        }
    }

    pub fn asset_id(&self) -> AssetId {
        match self {
            Self::Perp(m) | Self::BuilderPerp(m) => m.asset_id,
            Self::Spot(m) => m.asset_id,
            Self::Outcome(m) => m.asset_id,
        }
    }

    pub fn sz_decimals(&self) -> u32 {
        match self {
            Self::Perp(m) | Self::BuilderPerp(m) => m.sz_decimals,
            Self::Spot(m) => m.sz_decimals,
            Self::Outcome(_) => OUTCOME_SIZE_DECIMALS,
        }
    }

    /// Decimals a price may carry: `maxDecimals - szDecimals` for perps and spot.
    pub fn price_decimals(&self) -> u32 {
        match self {
            Self::Perp(m) | Self::BuilderPerp(m) => {
                HL_PERP_PRICE_MAX_DECIMALS.saturating_sub(m.sz_decimals)
            }
            Self::Spot(m) => HL_SPOT_PRICE_MAX_DECIMALS.saturating_sub(m.sz_decimals),
            Self::Outcome(_) => OUTCOME_PRICE_DECIMALS,
        }
    }

    pub fn is_delisted(&self) -> bool {
        match self {
            Self::Perp(m) | Self::BuilderPerp(m) => m.is_delisted,
            Self::Spot(_) | Self::Outcome(_) => false,
        }
    }

    pub fn perp(&self) -> Option<&PerpMarket> {
        match self {
            Self::Perp(m) | Self::BuilderPerp(m) => Some(m),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeQuestion {
    pub id: u32,
    pub outcomes: Vec<u32>,
    pub fallback_outcome: u32,
    pub settled: Vec<u32>,
    pub event: OutcomeEvent,
}

/// Something in the payloads the model could not use. The rest still parses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ParseIssue {
    SpotTokenMissing { pair: String, token_index: u32 },
    CollateralMissing { dex: String, token_index: u32 },
    DexMetaMissing { dex_index: u32 },
    DexSlotMismatch { dex_index: u32, dex: Option<String> },
    AssetPrefixMismatch { dex: String, coin: String },
    DuplicateTokenIndex { token_index: u32 },
    DuplicateCoin { coin: String },
    DuplicateAssetId { coin: String, asset_id: AssetId },
    SpotIdentityMismatch { coin: String, index: u32 },
    UsdcTokenMismatch { name: String },
    UnknownMarginMode { coin: String, margin_mode: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoinDecimals {
    pub price_decimals: u32,
    pub sz_decimals: u32,
}

#[derive(Debug, Clone, Default)]
pub struct MarketModel {
    markets: Vec<Market>,
    dexes: Vec<Dex>,
    tokens: Vec<SpotToken>,
    by_name: HashMap<String, usize>,
    token_by_index: HashMap<u32, usize>,
    token_by_name: HashMap<String, usize>,
    questions: BTreeMap<u32, OutcomeQuestion>,
    issues: Vec<ParseIssue>,
}

impl MarketModel {
    /// Main perps, then spot pairs, then builder perps, then outcome sides.
    pub fn markets(&self) -> &[Market] {
        &self.markets
    }

    pub fn listed(&self) -> impl Iterator<Item = &Market> {
        self.markets.iter().filter(|market| !market.is_delisted())
    }

    pub fn dexes(&self) -> &[Dex] {
        &self.dexes
    }

    pub fn tokens(&self) -> &[SpotToken] {
        &self.tokens
    }

    pub fn market(&self, name: &str) -> Option<&Market> {
        self.by_name.get(name).map(|&i| &self.markets[i])
    }

    /// The first token listed with this index.
    pub fn token(&self, index: u32) -> Option<&SpotToken> {
        self.token_by_index.get(&index).map(|&i| &self.tokens[i])
    }

    /// The last token listed with this name.
    pub fn token_named(&self, name: &str) -> Option<&SpotToken> {
        self.token_by_name.get(name).map(|&i| &self.tokens[i])
    }

    pub fn questions(&self) -> &BTreeMap<u32, OutcomeQuestion> {
        &self.questions
    }

    pub fn issues(&self) -> &[ParseIssue] {
        &self.issues
    }

    /// Asset id for any coin a feed may name, including outcome books not in the model.
    pub fn coin_asset_id(&self, coin: &str) -> Option<AssetId> {
        if let Some(OutcomeCoin::Book { encoding, .. }) = parse_outcome_coin(coin) {
            return AssetId::outcome(encoding);
        }
        self.market(coin).map(Market::asset_id)
    }

    pub fn coin_decimals(&self, coin: &str) -> Option<CoinDecimals> {
        if let Some(OutcomeCoin::Book { .. }) = parse_outcome_coin(coin) {
            return Some(CoinDecimals {
                price_decimals: OUTCOME_PRICE_DECIMALS,
                sz_decimals: OUTCOME_SIZE_DECIMALS,
            });
        }
        self.market(coin).map(|market| CoinDecimals {
            price_decimals: market.price_decimals(),
            sz_decimals: market.sz_decimals(),
        })
    }

    fn add(&mut self, market: Market) {
        if self.by_name.contains_key(market.name()) {
            self.issues.push(ParseIssue::DuplicateCoin {
                coin: market.name().to_owned(),
            });
            return;
        }
        self.by_name
            .insert(market.name().to_owned(), self.markets.len());
        self.markets.push(market);
    }
}

pub fn parse_markets(payloads: &MetaPayloads) -> MarketModel {
    let mut model = MarketModel::default();
    let spot_meta = payloads.spot_meta.as_ref();
    let wire_tokens = spot_meta.map_or(&[][..], |meta| &meta.tokens);
    model.tokens = wire_tokens
        .iter()
        .zip(token_display_names(wire_tokens))
        .map(|(token, name)| to_spot_token(token, name))
        .collect();
    for (position, token) in model.tokens.iter().enumerate() {
        match model.token_by_index.entry(token.index) {
            Entry::Occupied(_) => model.issues.push(ParseIssue::DuplicateTokenIndex {
                token_index: token.index,
            }),
            Entry::Vacant(slot) => {
                slot.insert(position);
            }
        }
    }
    if let Some(usdc) = model.token(USDC_TOKEN_INDEX)
        && usdc.name != DEFAULT_QUOTE_TOKEN
    {
        model.issues.push(ParseIssue::UsdcTokenMismatch {
            name: usdc.name.clone(),
        });
    }

    model.dexes = parse_dexes(payloads, &mut model);
    let dexes = model.dexes.clone();

    if let Some(main) = dexes.iter().find(|dex| dex.index == 0) {
        for (position, asset) in payloads.all_perp_metas[0].universe.iter().enumerate() {
            if asset.name.contains(BUILDER_DEX_SEPARATOR) {
                model.issues.push(ParseIssue::AssetPrefixMismatch {
                    dex: main.name.clone(),
                    coin: asset.name.clone(),
                });
                continue;
            }
            let market = to_perp_market(asset, position, main, &mut model.issues);
            model.add(market);
        }
    }

    let mut spot_indices = HashSet::new();
    for pair in spot_meta.map_or(&[][..], |meta| &meta.universe) {
        let token_at = |slot: usize| pair.tokens.get(slot).and_then(|&index| model.token(index));
        let (Some(base), Some(quote)) = (token_at(0), token_at(1)) else {
            for &token_index in &pair.tokens {
                if model.token(token_index).is_none() {
                    model.issues.push(ParseIssue::SpotTokenMissing {
                        pair: pair.name.clone(),
                        token_index,
                    });
                }
            }
            continue;
        };
        let (base, quote) = (base.clone(), quote.clone());
        let named_index = NAMED_SPOT_PAIR_INDEX
            .iter()
            .find(|(name, _)| *name == pair.name)
            .map(|(_, index)| *index);
        if pair.name != format!("@{}", pair.index) && named_index != Some(pair.index) {
            model.issues.push(ParseIssue::SpotIdentityMismatch {
                coin: pair.name.clone(),
                index: pair.index,
            });
            continue;
        }
        let asset_id = AssetId(SPOT_ASSET_ID_BASE + u64::from(pair.index));
        if !spot_indices.insert(pair.index) {
            model.issues.push(ParseIssue::DuplicateAssetId {
                coin: pair.name.clone(),
                asset_id,
            });
            continue;
        }
        model.add(Market::Spot(SpotMarket {
            name: pair.name.clone(),
            asset_id,
            sz_decimals: base.sz_decimals,
            short_name: base.display_name.clone(),
            pair_name: format!(
                "{}{SPOT_MARKET_NAME_SEPARATOR}{}",
                base.display_name, quote.display_name
            ),
            icon_url: icon_url(
                underlying_asset(&base.name, base.full_name.as_deref()),
                IconKind::Spot,
            ),
            ctx_index: pair.index,
            is_canonical: pair.is_canonical,
            base,
            quote,
        }));
    }

    for dex in dexes.iter().filter(|dex| dex.index != 0) {
        let prefix = format!("{}{BUILDER_DEX_SEPARATOR}", dex.name);
        for (position, asset) in payloads.all_perp_metas[dex.index as usize]
            .universe
            .iter()
            .enumerate()
        {
            if !asset.name.starts_with(&prefix) {
                model.issues.push(ParseIssue::AssetPrefixMismatch {
                    dex: dex.name.clone(),
                    coin: asset.name.clone(),
                });
                continue;
            }
            let market = to_perp_market(asset, position, dex, &mut model.issues);
            model.add(market);
        }
    }

    for (position, token) in model.tokens.iter().enumerate() {
        model.token_by_name.insert(token.name.clone(), position);
    }

    if let Some(outcome_meta) = &payloads.outcome_meta {
        add_outcomes(&mut model, outcome_meta);
    }
    model
}

fn add_outcomes(model: &mut MarketModel, meta: &wire::OutcomeMeta) {
    let mut question_of: HashMap<u32, OutcomeQuestion> = HashMap::new();
    for wire_question in &meta.questions {
        let question = OutcomeQuestion {
            id: wire_question.question,
            outcomes: wire_question.named_outcomes.clone(),
            fallback_outcome: wire_question.fallback_outcome,
            settled: wire_question.settled_named_outcomes.clone(),
            event: parse_outcome_event(&wire_question.name, &wire_question.description, None),
        };
        for &outcome in &question.outcomes {
            question_of.insert(outcome, question.clone());
        }
        model.questions.insert(question.id, question);
    }
    let fallbacks: HashSet<u32> = model
        .questions
        .values()
        .map(|question| question.fallback_outcome)
        .collect();

    for spec in meta
        .outcomes
        .iter()
        .filter(|spec| !fallbacks.contains(&spec.outcome))
    {
        let quote = model.token_named(&spec.quote_token).map_or_else(
            || QuoteToken {
                name: spec.quote_token.clone(),
                display_name: spec.quote_token.clone(),
                token_id: None,
            },
            SpotToken::quote,
        );
        let question = question_of.get(&spec.outcome);
        let question_event = question.map(|question| question.event.clone());
        let event = parse_outcome_event(&spec.name, &spec.description, question_event.as_ref());
        for (side, side_spec) in spec.side_specs.iter().enumerate() {
            let encoding = u64::from(OUTCOME_SIDE_SLOTS) * u64::from(spec.outcome) + side as u64;
            model.add(Market::Outcome(OutcomeMarket {
                name: format!("#{encoding}"),
                asset_id: AssetId::outcome(encoding)
                    .expect("a u32 outcome encodes far below u64::MAX"),
                quote: quote.clone(),
                outcome: spec.outcome,
                side: side as u32,
                side_name: outcome_side_name(spec, &event, side)
                    .unwrap_or_else(|| side_spec.name.clone()),
                question: question.map(|question| question.id),
                event: event.clone(),
                question_event: question_event.clone(),
            }));
        }
    }
}

fn to_spot_token(token: &wire::SpotToken, display_name: String) -> SpotToken {
    let underlying = underlying_asset(&token.name, token.full_name.as_deref());
    SpotToken {
        name: token.name.clone(),
        sz_decimals: token.sz_decimals,
        wei_decimals: token.wei_decimals,
        index: token.index,
        token_id: token.token_id.clone(),
        is_canonical: token.is_canonical,
        evm_contract: token.evm_contract.clone(),
        full_name: token.full_name.clone(),
        deployer_trading_fee_share: token.deployer_trading_fee_share.clone(),
        deployer_label: token.deployer_label.clone(),
        display_name,
        icon_url: icon_url(underlying, IconKind::Spot),
        transfer_decimals: token.wei_decimals
            + token
                .evm_contract
                .as_ref()
                .map_or(0, |evm| evm.evm_extra_wei_decimals),
        is_wrapped: underlying != token.name,
    }
}

fn parse_dexes(payloads: &MetaPayloads, model: &mut MarketModel) -> Vec<Dex> {
    let mut dexes = Vec::new();
    let slots = payloads.perp_dexs.len().max(payloads.all_perp_metas.len());
    for index in 0..slots {
        let dex_index = index as u32;
        let (Some(entry), Some(meta)) = (
            payloads.perp_dexs.get(index),
            payloads.all_perp_metas.get(index),
        ) else {
            model.issues.push(ParseIssue::DexMetaMissing { dex_index });
            continue;
        };
        let name = entry.as_ref().map_or("", |dex| dex.name.as_str());
        if (index == 0) != entry.is_none() || (index > 0 && name.is_empty()) {
            model.issues.push(ParseIssue::DexSlotMismatch {
                dex_index,
                dex: entry.as_ref().map(|dex| dex.name.clone()),
            });
            continue;
        }
        let Some(collateral_token) =
            resolve_collateral(payloads, model, name, meta.collateral_token)
        else {
            continue;
        };
        dexes.push(Dex {
            name: name.to_owned(),
            index: dex_index,
            collateral_token,
        });
    }
    dexes
}

/// Without spot meta only USDC collateral resolves, and a miss is not an issue yet.
fn resolve_collateral(
    payloads: &MetaPayloads,
    model: &mut MarketModel,
    dex: &str,
    token_index: u32,
) -> Option<QuoteToken> {
    if payloads.spot_meta.is_none() {
        return (token_index == USDC_TOKEN_INDEX).then(QuoteToken::usdc);
    }
    let token = model.token(token_index).map(SpotToken::quote);
    if token.is_none() {
        model.issues.push(ParseIssue::CollateralMissing {
            dex: dex.to_owned(),
            token_index,
        });
    }
    token
}

fn to_perp_market(
    asset: &wire::PerpAsset,
    position: usize,
    dex: &Dex,
    issues: &mut Vec<ParseIssue>,
) -> Market {
    let is_main = dex.index == 0;
    let short_name = if is_main {
        asset.name.clone()
    } else {
        asset.name[dex.name.len() + BUILDER_DEX_SEPARATOR.len()..].to_owned()
    };
    let position = position as u64;
    let asset_id = if is_main {
        AssetId(position)
    } else {
        AssetId(
            BUILDER_PERP_ASSET_ID_BASE
                + u64::from(dex.index) * BUILDER_PERP_SLOTS_PER_DEX
                + position,
        )
    };
    let market = PerpMarket {
        name: asset.name.clone(),
        asset_id,
        sz_decimals: asset.sz_decimals,
        quote: dex.collateral_token.clone(),
        pair_name: format!(
            "{short_name}{PERP_MARKET_NAME_SEPARATOR}{}",
            dex.collateral_token.display_name
        ),
        short_name,
        icon_url: icon_url(&asset.name, IconKind::Perp),
        ctx_index: position as u32,
        dex: dex.clone(),
        max_leverage: asset.max_leverage,
        margin_mode: margin_mode(asset, issues),
        is_delisted: asset.is_delisted == Some(true),
        deployer_fee_scale: asset
            .deployer_fee_scale
            .as_deref()
            .and_then(deployer_fee_scale),
        growth_mode: asset.growth_mode.as_deref() == Some("enabled"),
    };
    if is_main {
        Market::Perp(market)
    } else {
        Market::BuilderPerp(market)
    }
}

fn margin_mode(asset: &wire::PerpAsset, issues: &mut Vec<ParseIssue>) -> Option<MarginMode> {
    match asset.margin_mode.as_deref() {
        None => (asset.only_isolated == Some(true)).then_some(MarginMode::NoCross),
        Some("noCross") => Some(MarginMode::NoCross),
        Some("strictIsolated") => Some(MarginMode::StrictIsolated),
        Some(other) => {
            issues.push(ParseIssue::UnknownMarginMode {
                coin: asset.name.clone(),
                margin_mode: other.to_owned(),
            });
            Some(MarginMode::NoCross)
        }
    }
}

/// `Number(raw)` when finite and non-negative, so an empty string is 0.
fn deployer_fee_scale(raw: &str) -> Option<Decimal> {
    let scale = js::number(raw);
    if !scale.is_finite() || scale < 0.0 {
        return None;
    }
    let trimmed = js::trim(raw);
    Decimal::from_str(trimmed)
        .or_else(|_| Decimal::from_scientific(trimmed))
        .or_else(|_| Decimal::try_from(scale))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_coins_past_u64_have_no_asset_id() {
        let model = MarketModel::default();
        assert_eq!(
            model.coin_asset_id("#123").map(AssetId::get),
            Some(100_000_123)
        );
        assert_eq!(model.coin_asset_id("#18446744073709551615"), None);
        assert_eq!(model.coin_asset_id("#18446744073709551616"), None);
    }
}
