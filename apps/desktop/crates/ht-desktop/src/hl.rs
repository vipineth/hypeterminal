//! The Hyperliquid side: a tokio runtime on one background thread, the clients, and the tasks
//! that turn info responses and websocket frames into `MarketsUpdate`s.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Global, Task};
use ht_core::market::{MetaPayloads, parse_markets};
use ht_core::wire;
use ht_hl::Network;
use ht_hl::info::{InfoClient, InfoError, InfoRequest};
use ht_hl::ws::types::AllDexsAssetCtxs;
use ht_hl::ws::{ConnectionState, WsClient};
use serde::Deserialize;
use serde::de::IgnoredAny;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::markets::{AssetCtx, MarketsUpdate};

const META_RETRY: Duration = Duration::from_secs(5);

pub struct Hyperliquid {
    pub runtime: Handle,
    pub info: InfoClient,
    pub ws: Arc<WsClient>,
}

impl Global for Hyperliquid {}

impl Hyperliquid {
    /// The one network thread. Every network's clients run on it, so switching network starts
    /// no new thread.
    pub fn spawn_runtime() -> Handle {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime builds");
        let handle = runtime.handle().clone();
        std::thread::Builder::new()
            .name("hyperliquid".into())
            .spawn(move || runtime.block_on(std::future::pending::<()>()))
            .expect("spawn the network thread");
        handle
    }

    /// Clients for `network`. The websocket closes once the last clone of `ws` drops.
    pub fn on(runtime: &Handle, network: Network) -> Self {
        Self {
            info: InfoClient::new(network),
            ws: Arc::new(WsClient::new(runtime, network)),
            runtime: runtime.clone(),
        }
    }

    /// Loads every market and its context, then streams contexts until the receiver is dropped.
    pub fn market_updates(&self) -> UnboundedReceiver<MarketsUpdate> {
        let (tx, rx) = unbounded_channel();
        self.runtime
            .spawn(stream_markets(self.info.clone(), self.ws.clone(), tx));
        rx
    }
}

/// Meta for every dex, spot pair and outcome. Only an outcome failure leaves them out: nothing
/// shows outcomes yet, while a model missing spot would drop a saved spot selection.
pub(crate) async fn load_meta(info: &InfoClient) -> Result<MetaPayloads, InfoError> {
    let (perp_dexs, all_perp_metas, spot_meta, outcome_meta) = tokio::join!(
        info.request::<wire::PerpDexs>(&InfoRequest::PerpDexs),
        info.request::<Vec<wire::PerpMeta>>(&InfoRequest::AllPerpMetas),
        info.request::<wire::SpotMeta>(&InfoRequest::SpotMeta),
        info.request::<wire::OutcomeMeta>(&InfoRequest::OutcomeMeta),
    );
    Ok(MetaPayloads {
        perp_dexs: perp_dexs?,
        all_perp_metas: all_perp_metas?,
        spot_meta: Some(spot_meta?),
        outcome_meta: outcome_meta
            .inspect_err(|e| eprintln!("outcomeMeta: {e}"))
            .ok(),
    })
}

async fn stream_markets(info: InfoClient, ws: Arc<WsClient>, tx: UnboundedSender<MarketsUpdate>) {
    let payloads = loop {
        match load_meta(&info).await {
            Ok(payloads) => break payloads,
            Err(error) => {
                if tx.send(MarketsUpdate::Failed(error.to_string())).is_err() {
                    return;
                }
                tokio::time::sleep(META_RETRY).await;
            }
        }
    };
    let model = parse_markets(&payloads);
    for issue in model.issues() {
        eprintln!("market model: {issue:?}");
    }
    let universes = perp_universes(&payloads);
    if tx.send(MarketsUpdate::Model(Arc::new(model))).is_err() {
        return;
    }
    // Snapshots paint first; the feeds take over from there, as `useMarketsInfo` does.
    let dexes: Vec<Option<String>> = universes
        .iter()
        .map(|(dex, _)| (!dex.is_empty()).then(|| dex.clone()))
        .collect();
    load_ctxs(&info, &dexes, &tx).await;
    let mut perps = ws.all_dexs_asset_ctxs();
    let mut spots = ws.spot_asset_ctxs();
    loop {
        let ctxs = tokio::select! {
            Some(frame) = perps.recv() => named_perp_ctxs(&universes, frame),
            Some(frame) = spots.recv() => frame
                .into_iter()
                .map(|ctx| (ctx.coin.clone(), ctx.into()))
                .collect(),
            () = tx.closed() => return,
            else => return,
        };
        if tx.send(MarketsUpdate::Ctxs(ctxs)).is_err() {
            return;
        }
    }
}

/// Each dex's name (`""` for the main dex) and its universe's names, in context order.
fn perp_universes(payloads: &MetaPayloads) -> Vec<(String, Vec<String>)> {
    payloads
        .all_perp_metas
        .iter()
        .enumerate()
        .map(|(index, meta)| {
            let dex = payloads
                .perp_dexs
                .get(index)
                .and_then(Option::as_ref)
                .map_or_else(String::new, |dex| dex.name.clone());
            let names = meta
                .universe
                .iter()
                .map(|asset| asset.name.clone())
                .collect();
            (dex, names)
        })
        .collect()
}

/// Contexts are positional; pair each dex's with its universe. A dex listed after launch is skipped.
fn named_perp_ctxs(
    universes: &[(String, Vec<String>)],
    frame: AllDexsAssetCtxs,
) -> Vec<(String, AssetCtx)> {
    frame
        .ctxs
        .into_iter()
        .filter_map(|(dex, ctxs)| {
            let (_, names) = universes.iter().find(|(name, _)| *name == dex)?;
            Some(
                names
                    .clone()
                    .into_iter()
                    .zip(ctxs.into_iter().map(AssetCtx::from)),
            )
        })
        .flatten()
        .collect()
}

#[derive(Deserialize)]
struct Universe {
    universe: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct SpotCtx {
    coin: String,
    #[serde(flatten)]
    ctx: AssetCtx,
}

async fn load_ctxs(
    info: &InfoClient,
    dexes: &[Option<String>],
    tx: &UnboundedSender<MarketsUpdate>,
) {
    let mut requests = JoinSet::new();
    for dex in dexes {
        let (info, dex) = (info.clone(), dex.clone());
        requests.spawn(async move {
            let request = InfoRequest::MetaAndAssetCtxs { dex };
            let (meta, ctxs): (Universe, Vec<AssetCtx>) = info.request(&request).await?;
            Ok::<_, InfoError>(perp_ctxs(meta, ctxs))
        });
    }
    let info = info.clone();
    requests.spawn(async move {
        let (_, ctxs): (IgnoredAny, Vec<SpotCtx>) =
            info.request(&InfoRequest::SpotMetaAndAssetCtxs).await?;
        Ok(ctxs.into_iter().map(|spot| (spot.coin, spot.ctx)).collect())
    });
    while let Some(result) = requests.join_next().await {
        match result.expect("context request task") {
            Ok(ctxs) => {
                tx.send(MarketsUpdate::Ctxs(ctxs)).ok();
            }
            Err(error) => eprintln!("asset contexts: {error}"),
        }
    }
}

/// Contexts are positional; pair them with the universe from the same response, not the model's.
fn perp_ctxs(meta: Universe, ctxs: Vec<AssetCtx>) -> Vec<(String, AssetCtx)> {
    meta.universe
        .into_iter()
        .map(|asset| asset.name)
        .zip(ctxs)
        .collect()
}

/// The websocket's state, shown in the header.
pub struct Connection {
    state: ConnectionState,
    _watch: Task<()>,
}

impl Connection {
    pub fn new(mut state: watch::Receiver<ConnectionState>, cx: &mut Context<Self>) -> Self {
        let initial = *state.borrow_and_update();
        let watch = cx.spawn(async move |this, cx| {
            while state.changed().await.is_ok() {
                let next = *state.borrow_and_update();
                if this
                    .update(cx, |connection, cx| {
                        connection.state = next;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            state: initial,
            _watch: watch,
        }
    }

    pub fn state(&self) -> ConnectionState {
        self.state
    }
}

/// Read-only mainnet checks. Run with `cargo test -- --ignored live_`. They live in the binary's
/// unit tests: an integration test would rebuild `target/debug/hypeterminal` without the driver.
#[cfg(test)]
mod tests {
    use ht_core::market::{MarketKind, parse_markets};
    use ht_hl::Network;
    use ht_hl::info::InfoClient;

    use super::load_meta;

    #[tokio::test]
    #[ignore]
    async fn live_meta_parses_into_market_model() {
        let payloads = load_meta(&InfoClient::new(Network::Mainnet)).await.unwrap();
        assert!(payloads.spot_meta.is_some() && payloads.outcome_meta.is_some());
        let model = parse_markets(&payloads);

        assert_eq!(model.issues(), [], "mainnet meta parses cleanly");
        let count = |kind| model.markets().iter().filter(|m| m.kind() == kind).count();
        let perps = count(MarketKind::Perp) + count(MarketKind::BuilderPerp);
        assert!(perps > 300, "{perps} perp markets");
        assert!(count(MarketKind::Spot) > 0 && count(MarketKind::Outcome) > 0);
        assert!(model.market("BTC").is_some());
    }
}
