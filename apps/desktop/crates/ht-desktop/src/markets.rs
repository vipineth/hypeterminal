//! Every market and its live context, as one GPUI entity fed by the network side over a channel.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Task};
use ht_core::market::{Market, MarketKind, MarketModel};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::Deserialize;
use tokio::sync::mpsc::UnboundedReceiver;

/// Updates are applied at most once per frame, however fast they arrive.
pub const FRAME: Duration = Duration::from_millis(16);

/// A market's context from `metaAndAssetCtxs` or `spotMetaAndAssetCtxs`. Numbers stay API strings.
/// Spot contexts carry no open interest or funding.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCtx {
    pub mark_px: Option<String>,
    /// Refreshed by `allMids` between context snapshots.
    pub mid_px: Option<String>,
    pub prev_day_px: Option<String>,
    pub day_ntl_vlm: Option<String>,
    pub open_interest: Option<String>,
    pub funding: Option<String>,
}

impl AssetCtx {
    /// The freshest price: the live mid, else the snapshot's mark.
    pub fn price(&self) -> Option<&str> {
        self.mid_px.as_deref().or(self.mark_px.as_deref())
    }

    pub fn change_24h(&self) -> Option<f64> {
        change_24h(self.prev_day_px.as_deref()?, self.price()?)
    }

    pub fn oi_usd(&self) -> Option<f64> {
        oi_usd(self.open_interest.as_deref()?, self.mark_px.as_deref()?)
    }
}

/// `get24hChange` from `apps/terminal/src/domain/market/calculations.ts`: percentage points.
pub fn change_24h(prev_day_px: &str, mark_px: &str) -> Option<f64> {
    let prev = Decimal::from_str(prev_day_px).ok()?;
    let mark = Decimal::from_str(mark_px).ok()?;
    if prev.is_zero() {
        return None;
    }
    ((mark - prev) / prev * Decimal::ONE_HUNDRED).to_f64()
}

/// `getOiUsd` from the same file: open interest in coins times the mark price.
pub fn oi_usd(open_interest: &str, mark_px: &str) -> Option<f64> {
    let oi = Decimal::from_str(open_interest).ok()?;
    let px = Decimal::from_str(mark_px).ok()?;
    oi.checked_mul(px)?.to_f64()
}

/// `BTC-USDC`, `PURR/USDC`: what the web shows as the market's name.
pub fn pair_name(market: &Market) -> &str {
    match market {
        Market::Perp(m) | Market::BuilderPerp(m) => &m.pair_name,
        Market::Spot(m) => &m.pair_name,
        Market::Outcome(m) => &m.name,
    }
}

/// What the network side sends.
#[derive(Debug, Clone)]
pub enum MarketsUpdate {
    Model(Arc<MarketModel>),
    /// Context snapshots keyed by market name.
    Ctxs(Vec<(String, AssetCtx)>),
    /// One `allMids` frame: coin to mid price.
    Mids(HashMap<String, String>),
    Failed(String),
}

/// Updates that arrived within one frame, merged so later values win.
#[derive(Debug, Default)]
pub struct Batch {
    model: Option<Arc<MarketModel>>,
    ctxs: HashMap<String, AssetCtx>,
    mids: HashMap<String, String>,
    failed: Option<String>,
}

impl Batch {
    pub fn push(&mut self, update: MarketsUpdate) {
        match update {
            MarketsUpdate::Model(model) => self.model = Some(model),
            MarketsUpdate::Ctxs(ctxs) => {
                for (name, ctx) in ctxs {
                    self.mids.remove(&name);
                    self.ctxs.insert(name, ctx);
                }
            }
            MarketsUpdate::Mids(mids) => self.mids.extend(mids),
            MarketsUpdate::Failed(error) => self.failed = Some(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Load {
    Loading,
    Ready,
    Failed(String),
}

pub struct Markets {
    model: Arc<MarketModel>,
    ctxs: HashMap<String, AssetCtx>,
    load: Load,
    _pump: Task<()>,
}

impl Markets {
    /// Drains `updates` into this entity: one `notify` per frame at most.
    pub fn new(mut updates: UnboundedReceiver<MarketsUpdate>, cx: &mut Context<Self>) -> Self {
        let pump = cx.spawn(async move |this, cx| {
            while let Some(first) = updates.recv().await {
                let mut batch = Batch::default();
                batch.push(first);
                while let Ok(next) = updates.try_recv() {
                    batch.push(next);
                }
                let applied = this.update(cx, |markets, cx| {
                    markets.apply(batch);
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
                cx.background_executor().timer(FRAME).await;
            }
        });
        Self {
            model: Arc::default(),
            ctxs: HashMap::new(),
            load: Load::Loading,
            _pump: pump,
        }
    }

    fn apply(&mut self, batch: Batch) {
        if let Some(model) = batch.model {
            self.model = model;
            self.load = Load::Ready;
        }
        self.ctxs.extend(batch.ctxs);
        for (coin, mid) in batch.mids {
            self.ctxs.entry(coin).or_default().mid_px = Some(mid);
        }
        if let Some(error) = batch.failed
            && self.load != Load::Ready
        {
            self.load = Load::Failed(error);
        }
    }

    pub fn load(&self) -> &Load {
        &self.load
    }

    pub fn market(&self, name: &str) -> Option<&Market> {
        self.model.market(name)
    }

    /// The web selector's list: listed perps, spot pairs and builder perps. Outcomes have their own page.
    pub fn tradable(&self) -> impl Iterator<Item = &Market> {
        self.model
            .listed()
            .filter(|market| market.kind() != MarketKind::Outcome)
    }

    pub fn ctx(&self, name: &str) -> Option<&AssetCtx> {
        self.ctxs.get(name)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};
    use ht_core::market::{MetaPayloads, parse_markets};
    use serde_json::json;
    use tokio::sync::mpsc::unbounded_channel;

    /// Two main perps, a builder perp and two spot pairs, with no network.
    pub fn fake_model() -> Arc<MarketModel> {
        let token = |name: &str, index: u32| {
            json!({
                "name": name, "szDecimals": 2, "weiDecimals": 8, "index": index,
                "tokenId": format!("0x{index:032x}"), "isCanonical": true, "evmContract": null,
                "fullName": null, "deployerTradingFeeShare": "0.0"
            })
        };
        let asset = |name: &str| json!({ "name": name, "szDecimals": 3, "maxLeverage": 20 });
        let payloads: MetaPayloads = serde_json::from_value(json!({
            "perpDexs": [null, { "name": "xyz", "fullName": "XYZ", "deployer": null,
                "oracleUpdater": null, "feeRecipient": null }],
            "allPerpMetas": [
                { "universe": [asset("BTC"), asset("ETH"), asset("SOL")], "collateralToken": 0 },
                { "universe": [asset("xyz:ETHX")], "collateralToken": 0 },
            ],
            "spotMeta": {
                "universe": [
                    { "tokens": [1, 0], "name": "PURR/USDC", "index": 0, "isCanonical": true },
                    { "tokens": [2, 0], "name": "@1", "index": 1, "isCanonical": false },
                ],
                "tokens": [token("USDC", 0), token("PURR", 1), token("UETH", 2)],
            },
        }))
        .unwrap();
        let model = parse_markets(&payloads);
        assert!(model.issues().is_empty(), "{:?}", model.issues());
        Arc::new(model)
    }

    pub fn ctx(price: &str, prev: &str, volume: &str) -> AssetCtx {
        AssetCtx {
            mark_px: Some(price.into()),
            mid_px: None,
            prev_day_px: Some(prev.into()),
            day_ntl_vlm: Some(volume.into()),
            open_interest: Some("10".into()),
            funding: Some("0.0000125".into()),
        }
    }

    #[test]
    fn change_24h_matches_the_web_formula() {
        assert_eq!(change_24h("100", "110"), Some(10.0));
        assert_eq!(change_24h("200", "150"), Some(-25.0));
        assert_eq!(change_24h("0", "1"), None);
        assert_eq!(change_24h("", "1"), None);
        assert_eq!(change_24h("1", "abc"), None);
    }

    #[test]
    fn oi_usd_is_coins_times_mark() {
        assert_eq!(oi_usd("2.5", "40000"), Some(100_000.0));
        assert_eq!(oi_usd("x", "1"), None);
    }

    #[test]
    fn price_prefers_the_live_mid() {
        let mut ctx = ctx("100", "90", "1");
        assert_eq!(ctx.price(), Some("100"));
        ctx.mid_px = Some("101".into());
        assert_eq!(ctx.price(), Some("101"));
        assert_eq!(
            ctx.oi_usd(),
            Some(1000.0),
            "open interest values at the mark"
        );
    }

    #[test]
    fn a_batch_keeps_the_latest_value_per_coin() {
        let mut batch = Batch::default();
        batch.push(MarketsUpdate::Mids(HashMap::from([(
            "BTC".into(),
            "1".into(),
        )])));
        batch.push(MarketsUpdate::Mids(HashMap::from([
            ("BTC".into(), "2".into()),
            ("ETH".into(), "3".into()),
        ])));
        batch.push(MarketsUpdate::Ctxs(vec![(
            "ETH".into(),
            ctx("4", "4", "4"),
        )]));
        assert_eq!(batch.mids, HashMap::from([("BTC".into(), "2".into())]));
        assert_eq!(
            batch.ctxs["ETH"].price(),
            Some("4"),
            "a newer snapshot replaces an older mid"
        );
    }

    #[gpui_kit::test]
    async fn a_fake_feed_updates_the_entity_once_per_frame(cx: &mut TestAppContext) {
        let (tx, rx) = unbounded_channel();
        let markets = cx.new(|cx| Markets::new(rx, cx));
        let notified = std::rc::Rc::new(std::cell::Cell::new(0));
        let _observe = cx.update(|cx| {
            let notified = notified.clone();
            cx.observe(&markets, move |_, _| notified.set(notified.get() + 1))
        });

        tx.send(MarketsUpdate::Model(fake_model())).unwrap();
        tx.send(MarketsUpdate::Ctxs(vec![(
            "BTC".into(),
            ctx("100", "80", "5"),
        )]))
        .unwrap();
        for px in 0..50 {
            let mids = HashMap::from([("BTC".to_string(), format!("{}", 100 + px))]);
            tx.send(MarketsUpdate::Mids(mids)).unwrap();
        }
        cx.run_until_parked();

        markets.read_with(cx, |markets, _| {
            assert_eq!(markets.load(), &Load::Ready);
            assert_eq!(markets.ctx("BTC").unwrap().price(), Some("149"));
            assert_eq!(markets.ctx("BTC").unwrap().change_24h(), Some(86.25));
            assert_eq!(markets.tradable().count(), 6);
        });
        assert_eq!(notified.get(), 1, "52 updates in one frame notify once");

        tx.send(MarketsUpdate::Mids(HashMap::from([(
            "BTC".into(),
            "7".into(),
        )])))
        .unwrap();
        cx.run_until_parked();
        assert_eq!(notified.get(), 1, "the next update waits for the frame");
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        assert_eq!(notified.get(), 2);
        markets.read_with(cx, |markets, _| {
            assert_eq!(markets.ctx("BTC").unwrap().price(), Some("7"));
        });
    }

    #[gpui_kit::test]
    async fn a_failed_load_is_visible_until_a_retry_succeeds(cx: &mut TestAppContext) {
        let (tx, rx) = unbounded_channel();
        let markets = cx.new(|cx| Markets::new(rx, cx));
        tx.send(MarketsUpdate::Failed("offline".into())).unwrap();
        cx.run_until_parked();
        markets.read_with(cx, |markets, _| {
            assert_eq!(markets.load(), &Load::Failed("offline".into()));
        });
        tx.send(MarketsUpdate::Model(fake_model())).unwrap();
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        markets.read_with(cx, |markets, _| assert_eq!(markets.load(), &Load::Ready));
    }
}
