//! Settings kept across launches, as one small JSON file in the app's data dir.

use std::path::{Path, PathBuf};

use gpui_kit::{Context, SharedString};
use ht_hl::Network;
use serde::{Deserialize, Serialize};

/// The web's `DEFAULT_MARKET_NAME`.
pub const DEFAULT_MARKET: &str = "BTC";

/// The web's `DEFAULT_MARKET_ORDER_SLIPPAGE_PERCENT`, `MARKET_ORDER_SLIPPAGE_MIN_PERCENT` and
/// `MARKET_ORDER_SLIPPAGE_MAX_PERCENT`.
pub const DEFAULT_SLIPPAGE_PERCENT: f64 = 2.5;
pub const MIN_SLIPPAGE_PERCENT: f64 = 0.1;
pub const MAX_SLIPPAGE_PERCENT: f64 = 5.;

/// Field names and defaults match the web's global settings store (`use-global-settings-store.ts`).
/// A field missing from an older file reads as its default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub selected_market: Option<String>,
    /// `"mainnet"` (the default) or `"testnet"`.
    pub network: Option<String>,
    /// The connected trading account. Its agent key is in the Keychain, never here.
    pub account: Option<SavedAccount>,
    /// Starred markets in the order they were starred. `None` is a fresh install: the web's defaults.
    #[serde(default)]
    pub favorites: Option<Vec<String>>,
    /// Percent, as the web stores it. Read it through [`Settings::slippage_percent`].
    pub market_order_slippage_percent: Option<f64>,
    pub show_orderbook_in_quote: Option<bool>,
    pub theme: Option<Theme>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAccount {
    pub address: String,
    /// `"mainnet"` or `"testnet"`: a key approved on one network does nothing on the other.
    pub network: String,
}

impl Settings {
    pub fn network(&self) -> Network {
        match self.network.as_deref() {
            Some("testnet") => Network::Testnet,
            _ => Network::Mainnet,
        }
    }

    /// Clamped to the web's range, as its store does on read and write.
    pub fn slippage_percent(&self) -> f64 {
        clamp_slippage(
            self.market_order_slippage_percent
                .unwrap_or(DEFAULT_SLIPPAGE_PERCENT),
        )
    }

    /// The web's `useMarketOrderSlippageBps`: what `ht_core::order_plan` takes as `slippage_bps`.
    #[cfg_attr(not(test), expect(dead_code, reason = "order entry (M13) reads it"))]
    pub fn slippage_bps(&self) -> f64 {
        self.slippage_percent() * 100.
    }

    pub fn orderbook_in_quote(&self) -> bool {
        self.show_orderbook_in_quote.unwrap_or(false)
    }

    pub fn theme(&self) -> Theme {
        self.theme.unwrap_or_default()
    }
}

/// A value that is not a number (NaN) reads as the default.
pub fn clamp_slippage(percent: f64) -> f64 {
    if percent.is_nan() {
        return DEFAULT_SLIPPAGE_PERCENT;
    }
    percent.clamp(MIN_SLIPPAGE_PERCENT, MAX_SLIPPAGE_PERCENT)
}

#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join("settings.json"),
        }
    }

    /// A missing or unreadable file is a fresh install.
    pub fn load(&self) -> Settings {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, settings: &Settings) {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let json = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
            let partial = self.path.with_extension("json.partial");
            std::fs::write(&partial, json)?;
            std::fs::rename(partial, &self.path)
        };
        if let Err(error) = write() {
            eprintln!("saving {}: {error}", self.path.display());
        }
    }
}

/// The market every panel shows. Writes through to the settings file.
pub struct SelectedMarket {
    name: SharedString,
    store: Store,
}

impl SelectedMarket {
    pub fn new(store: Store) -> Self {
        let name = store
            .load()
            .selected_market
            .unwrap_or_else(|| DEFAULT_MARKET.into());
        Self {
            name: name.into(),
            store,
        }
    }

    pub fn name(&self) -> &SharedString {
        &self.name
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.name == name {
            return;
        }
        self.name = SharedString::from(name.to_owned());
        let mut settings = self.store.load();
        settings.selected_market = Some(name.to_owned());
        self.store.save(&settings);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ht-desktop-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        dir
    }

    #[gpui_kit::test]
    fn the_selected_market_survives_a_relaunch(cx: &mut TestAppContext) {
        let dir = temp_dir("relaunch");
        let first = cx.new(|_| SelectedMarket::new(Store::in_dir(&dir)));
        first.read_with(cx, |selected, _| {
            assert_eq!(selected.name(), DEFAULT_MARKET)
        });
        first.update(cx, |selected, cx| selected.select("ETH", cx));

        let second = cx.new(|_| SelectedMarket::new(Store::in_dir(&dir)));
        second.read_with(cx, |selected, _| assert_eq!(selected.name(), "ETH"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn network_defaults_to_mainnet() {
        assert_eq!(Settings::default().network(), Network::Mainnet);
        let testnet = Settings {
            network: Some("testnet".into()),
            ..Settings::default()
        };
        assert_eq!(testnet.network(), Network::Testnet);
    }

    #[test]
    fn a_corrupt_file_reads_as_defaults() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{not json").unwrap();
        assert_eq!(Store::in_dir(&dir).load(), Settings::default());
        std::fs::remove_dir_all(dir).ok();
    }
}
