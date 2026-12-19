//! Every market and its live context, as one GPUI entity. The network side sends the market list
//! and every market's context over a channel; the selected market's context also streams on its own.

use std::collections::HashMap;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Entity, Subscription, Task};
use ht_core::market::{Market, MarketKind, MarketModel};
use ht_hl::ws::types::{PerpAssetCtx, SpotAssetCtx};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::Deserialize;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::feeds::{CtxCoin, Feeds, Live};
use crate::store::SelectedMarket;

/// Updates are applied at most once per frame, however fast they arrive.
pub const FRAME: Duration = Duration::from_millis(16);

/// A market's context, from the info snapshots on launch and the context feeds after. Numbers stay
/// API strings. Spot contexts carry no oracle price, open interest or funding.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCtx {
    /// The price every view shows, as on the web.
    pub mark_px: Option<String>,
    pub oracle_px: Option<String>,
    pub prev_day_px: Option<String>,
    pub day_ntl_vlm: Option<String>,
    pub open_interest: Option<String>,
    pub funding: Option<String>,
    /// The book mid. The web's positions and balances tables price with it (`allMids`).
    pub mid_px: Option<String>,
}

impl From<PerpAssetCtx> for AssetCtx {
    fn from(ctx: PerpAssetCtx) -> Self {
        Self {
            mark_px: Some(ctx.mark_px),
            oracle_px: Some(ctx.oracle_px),
            prev_day_px: Some(ctx.prev_day_px),
            day_ntl_vlm: Some(ctx.day_ntl_vlm),
            open_interest: Some(ctx.open_interest),
            funding: Some(ctx.funding),
            mid_px: ctx.mid_px,
        }
    }
}

impl From<SpotAssetCtx> for AssetCtx {
    fn from(ctx: SpotAssetCtx) -> Self {
        Self {
            mark_px: Some(ctx.mark_px),
            prev_day_px: Some(ctx.prev_day_px),
            day_ntl_vlm: Some(ctx.day_ntl_vlm),
            mid_px: ctx.mid_px,
            ..Self::default()
        }
    }
}

impl AssetCtx {
    pub fn change_24h(&self) -> Option<f64> {
        change_24h(self.prev_day_px.as_deref()?, self.mark_px.as_deref()?)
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
    /// Contexts keyed by market name.
    Ctxs(Vec<(String, AssetCtx)>),
    Failed(String),
}

/// Updates that arrived within one frame, merged so later values win.
#[derive(Debug, Default)]
pub struct Batch {
    model: Option<Arc<MarketModel>>,
    ctxs: HashMap<String, AssetCtx>,
    failed: Option<String>,
}

impl Batch {
    pub fn push(&mut self, update: MarketsUpdate) {
        match update {
            MarketsUpdate::Model(model) => self.model = Some(model),
            MarketsUpdate::Ctxs(ctxs) => self.ctxs.extend(ctxs),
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
    follow: Option<Follow>,
    _pump: Task<()>,
}

/// The selected market's `activeAssetCtx` stream, as the web's header subscribes to it.
struct Follow {
    selected: Entity<SelectedMarket>,
    feeds: Rc<dyn Feeds>,
    active: Option<Active>,
    _observer: Subscription,
}

struct Active {
    name: String,
    coin: CtxCoin,
    _live: Live,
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
                    markets.stream_selected(cx);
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
            follow: None,
            _pump: pump,
        }
    }

    /// Streams the selected market's context from now on, switching with the selection.
    pub fn follow(
        &mut self,
        selected: Entity<SelectedMarket>,
        feeds: Rc<dyn Feeds>,
        cx: &mut Context<Self>,
    ) {
        let observer = cx.observe(&selected, |markets, _, cx| markets.stream_selected(cx));
        self.follow = Some(Follow {
            selected,
            feeds,
            active: None,
            _observer: observer,
        });
        self.stream_selected(cx);
    }

    /// Idempotent: keeps the stream while the selected market resolves to the same coin.
    fn stream_selected(&mut self, cx: &mut Context<Self>) {
        let Some(follow) = &mut self.follow else {
            return;
        };
        let name = follow.selected.read(cx).name().to_string();
        let coin = self.model.market(&name).and_then(CtxCoin::of);
        let current = follow
            .active
            .as_ref()
            .map(|active| (&active.name, &active.coin));
        if current == coin.as_ref().map(|coin| (&name, coin)) {
            return;
        }
        follow.active = coin.map(|coin| Active {
            _live: Live::spawn(
                follow.feeds.asset_ctx(&coin),
                cx,
                Self::apply_selected,
                |_, _| {},
            ),
            name,
            coin,
        });
    }

    fn apply_selected(&mut self, mut ctxs: Vec<AssetCtx>) {
        let name = self
            .follow
            .as_ref()
            .and_then(|follow| follow.active.as_ref());
        if let (Some(active), Some(ctx)) = (name, ctxs.pop()) {
            self.ctxs.insert(active.name.clone(), ctx);
        }
    }

    fn apply(&mut self, batch: Batch) {
        if let Some(model) = batch.model {
            self.model = model;
            self.load = Load::Ready;
        }
        self.ctxs.extend(batch.ctxs);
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

    pub fn model(&self) -> &MarketModel {
        &self.model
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
            oracle_px: Some(price.into()),
            prev_day_px: Some(prev.into()),
            day_ntl_vlm: Some(volume.into()),
            open_interest: Some("10".into()),
            funding: Some("0.0000125".into()),
            mid_px: None,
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
    fn a_batch_keeps_the_latest_context_per_market() {
        let mut batch = Batch::default();
        batch.push(MarketsUpdate::Ctxs(vec![
            ("BTC".into(), ctx("1", "1", "1")),
            ("ETH".into(), ctx("3", "3", "3")),
        ]));
        batch.push(MarketsUpdate::Ctxs(vec![(
            "BTC".into(),
            ctx("2", "2", "2"),
        )]));
        assert_eq!(batch.ctxs["BTC"].mark_px.as_deref(), Some("2"));
        assert_eq!(batch.ctxs["ETH"].mark_px.as_deref(), Some("3"));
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
        for px in 0..50 {
            let update = ("BTC".to_string(), ctx(&format!("{}", 100 + px), "80", "5"));
            tx.send(MarketsUpdate::Ctxs(vec![update])).unwrap();
        }
        cx.run_until_parked();

        markets.read_with(cx, |markets, _| {
            assert_eq!(markets.load(), &Load::Ready);
            assert_eq!(markets.ctx("BTC").unwrap().mark_px.as_deref(), Some("149"));
            assert_eq!(markets.tradable().count(), 6);
        });
        assert_eq!(notified.get(), 1, "51 updates in one frame notify once");

        tx.send(MarketsUpdate::Ctxs(vec![(
            "BTC".into(),
            ctx("7", "80", "5"),
        )]))
        .unwrap();
        cx.run_until_parked();
        assert_eq!(notified.get(), 1, "the next update waits for the frame");
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
        assert_eq!(notified.get(), 2);
        markets.read_with(cx, |markets, _| {
            assert_eq!(markets.ctx("BTC").unwrap().mark_px.as_deref(), Some("7"));
        });
    }

    #[test]
    fn live_contexts_keep_what_the_header_shows() {
        let frame = |channel: &str| {
            let path = format!(
                "{}/../ht-hl/tests/fixtures/{channel}.jsonl",
                env!("CARGO_MANIFEST_DIR")
            );
            let line = std::fs::read_to_string(path).unwrap();
            let value: serde_json::Value =
                serde_json::from_str(line.lines().next().unwrap()).unwrap();
            value["data"]["ctx"].clone()
        };
        let perp: PerpAssetCtx = serde_json::from_value(frame("activeAssetCtx")).unwrap();
        let perp = AssetCtx::from(perp);
        assert!(perp.mark_px.is_some() && perp.oracle_px.is_some() && perp.funding.is_some());
        assert!(perp.change_24h().is_some() && perp.oi_usd().is_some());
        let spot: SpotAssetCtx = serde_json::from_value(frame("activeSpotAssetCtx")).unwrap();
        let spot = AssetCtx::from(spot);
        assert!(spot.mark_px.is_some() && spot.change_24h().is_some());
        assert_eq!(
            (
                spot.oracle_px.as_deref(),
                spot.funding.as_deref(),
                spot.oi_usd()
            ),
            (None, None, None)
        );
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
