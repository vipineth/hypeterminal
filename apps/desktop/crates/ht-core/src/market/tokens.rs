//! Token display names and icons. Port of `apps/terminal/src/domain/market/tokens.ts` and the
//! constants it reads from `apps/terminal/src/config/{app,tokens}.ts`.

use std::collections::{HashMap, HashSet};

use crate::wire;

pub const DEFAULT_QUOTE_TOKEN: &str = "USDC";
pub const TOKEN_ICON_BASE_URL: &str = "https://app.hyperliquid.xyz/coins";

/// `ASSET_REPLACEMENTS`: wrapped token name to the asset it stands for.
const ASSET_REPLACEMENTS: &[(&str, &str)] = &[("USDT0", "USDT")];
/// `NO_SPOT_PREFIX_ASSETS`: spot tokens whose icon has no `_spot` suffix.
const NO_SPOT_PREFIX_ASSETS: &[(&str, &str)] = &[("USDC", "USDC")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Perp,
    Spot,
}

fn lookup<'a>(table: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    table
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

/// The asset a token stands for: `USDT0` is USDT, Unit's `UBTC` is BTC.
pub fn underlying_asset<'a>(name: &'a str, full_name: Option<&str>) -> &'a str {
    if let Some(replacement) = lookup(ASSET_REPLACEMENTS, name) {
        return replacement;
    }
    if full_name.is_some_and(|full_name| full_name.starts_with("Unit")) && name.starts_with('U') {
        return &name[1..];
    }
    name
}

/// Shows a token by its underlying asset unless another token already owns that name or two
/// tokens claim the same alias.
pub fn token_display_names(tokens: &[wire::SpotToken]) -> Vec<String> {
    let real_names: HashSet<&str> = tokens.iter().map(|token| token.name.as_str()).collect();
    let aliases: Vec<&str> = tokens
        .iter()
        .map(|token| underlying_asset(&token.name, token.full_name.as_deref()))
        .collect();
    let mut claims: HashMap<&str, usize> = HashMap::new();
    for alias in &aliases {
        *claims.entry(alias).or_default() += 1;
    }
    tokens
        .iter()
        .zip(&aliases)
        .map(|(token, alias)| {
            let shared = real_names.contains(alias) || claims[alias] != 1;
            if shared {
                token.name.clone()
            } else {
                (*alias).to_owned()
            }
        })
        .collect()
}

pub fn icon_url(token_name: &str, kind: IconKind) -> String {
    match kind {
        IconKind::Spot => match lookup(NO_SPOT_PREFIX_ASSETS, token_name) {
            Some(icon) => format!("{TOKEN_ICON_BASE_URL}/{icon}.svg"),
            None => format!("{TOKEN_ICON_BASE_URL}/{token_name}_spot.svg"),
        },
        IconKind::Perp => format!("{TOKEN_ICON_BASE_URL}/{token_name}.svg"),
    }
}
