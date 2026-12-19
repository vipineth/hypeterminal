//! Per-market websocket feeds for the panels, behind a trait so tests can drive them by hand.

use std::sync::Arc;

use gpui_kit::{App, Context, Task};
use ht_core::book::{RawBook, RawLevel, RawTrade};
use ht_core::market::Market;
use ht_hl::ws::types::{ActiveAssetCtx, ActiveSpotAssetCtx, L2Book, Level, Trade};
use ht_hl::ws::{Feed, FeedData, WsClient};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::watch;

use crate::hl::Hyperliquid;
use crate::markets::{AssetCtx, FRAME};

/// One live subscription as the UI sees it. Dropping it unsubscribes.
pub struct Stream<T> {
    pub data: UnboundedReceiver<T>,
    /// `true` while the server has gone quiet past the feed's threshold, or the socket is down.
    pub stale: watch::Receiver<bool>,
}

/// The `l2Book` parameters the book panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookParams {
    pub coin: String,
    pub n_sig_figs: u8,
    pub mantissa: Option<u8>,
}

/// The coin a market's live context streams under. Spot answers on its own channel, so the kind
/// picks the subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtxCoin {
    Perp(String),
    Spot(String),
}

impl CtxCoin {
    /// Outcomes have no context feed.
    pub fn of(market: &Market) -> Option<Self> {
        match market {
            Market::Perp(m) | Market::BuilderPerp(m) => Some(Self::Perp(m.name.clone())),
            Market::Spot(m) => Some(Self::Spot(m.name.clone())),
            Market::Outcome(_) => None,
        }
    }
}

pub trait Feeds {
    fn l2_book(&self, params: &BookParams) -> Stream<RawBook>;
    fn trades(&self, coin: &str) -> Stream<Vec<RawTrade>>;
    fn asset_ctx(&self, coin: &CtxCoin) -> Stream<AssetCtx>;
}

/// The real feeds: the app's shared websocket.
pub struct HlFeeds {
    runtime: Handle,
    ws: Arc<WsClient>,
}

impl HlFeeds {
    /// `None` without a network, as in headless shell tests.
    pub fn from_app(cx: &App) -> Option<Self> {
        let hl = cx.try_global::<Hyperliquid>()?;
        Some(Self {
            runtime: hl.runtime.clone(),
            ws: hl.ws.clone(),
        })
    }
}

impl Feeds for HlFeeds {
    fn l2_book(&self, params: &BookParams) -> Stream<RawBook> {
        let feed = self
            .ws
            .l2_book(&params.coin, Some(params.n_sig_figs), params.mantissa);
        forward(&self.runtime, feed, raw_book)
    }

    fn trades(&self, coin: &str) -> Stream<Vec<RawTrade>> {
        forward(&self.runtime, self.ws.trades(coin), |trades: Vec<Trade>| {
            trades.into_iter().map(raw_trade).collect()
        })
    }

    fn asset_ctx(&self, coin: &CtxCoin) -> Stream<AssetCtx> {
        match coin {
            CtxCoin::Perp(coin) => forward(
                &self.runtime,
                self.ws.active_asset_ctx(coin),
                |frame: ActiveAssetCtx| frame.ctx.into(),
            ),
            CtxCoin::Spot(coin) => forward(
                &self.runtime,
                self.ws.active_spot_asset_ctx(coin),
                |frame: ActiveSpotAssetCtx| frame.ctx.into(),
            ),
        }
    }
}

/// Moves a feed onto a channel the UI thread can read. The task, and with it the server
/// subscription, ends as soon as the `Stream` is dropped, even if no frame ever arrives again.
pub(crate) fn forward<T, U>(runtime: &Handle, mut feed: Feed<T>, map: fn(T) -> U) -> Stream<U>
where
    T: FeedData + Send + 'static,
    U: Send + 'static,
{
    let (tx, data) = unbounded_channel();
    let stale = feed.watch_stale();
    runtime.spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = tx.closed() => break,
                item = feed.recv() => {
                    let Some(item) = item else { break };
                    if tx.send(map(item)).is_err() {
                        break;
                    }
                }
            }
        }
    });
    Stream { data, stale }
}

fn raw_level(level: Level) -> RawLevel {
    RawLevel {
        px: level.px,
        sz: level.sz,
        n: level.n.into(),
    }
}

fn raw_book(book: L2Book) -> RawBook {
    let [bids, asks] = book.levels;
    RawBook {
        levels: [
            bids.into_iter().map(raw_level).collect(),
            asks.into_iter().map(raw_level).collect(),
        ],
        spread: book.spread,
    }
}

fn raw_trade(trade: Trade) -> RawTrade {
    RawTrade {
        coin: trade.coin,
        side: trade.side,
        px: trade.px,
        sz: trade.sz,
        time: i64::try_from(trade.time).unwrap_or(i64::MAX),
        hash: trade.hash,
        tid: trade.tid,
    }
}

/// A stream consumed by a view: updates are batched per frame, staleness is mirrored.
/// Dropping it cancels both tasks and so drops the stream.
pub struct Live {
    _data: Task<()>,
    _stale: Task<()>,
}

impl Live {
    /// `apply` gets every update that arrived within one frame, oldest first.
    pub fn spawn<V: 'static, T: 'static>(
        stream: Stream<T>,
        cx: &mut Context<V>,
        apply: fn(&mut V, Vec<T>),
        set_stale: fn(&mut V, bool),
    ) -> Self {
        let Stream {
            mut data,
            mut stale,
        } = stream;
        let data = cx.spawn(async move |this, cx| {
            while let Some(first) = data.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = data.try_recv() {
                    batch.push(next);
                }
                let applied = this.update(cx, |view, cx| {
                    apply(view, batch);
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
                cx.background_executor().timer(FRAME).await;
            }
        });
        let stale = cx.spawn(async move |this, cx| {
            loop {
                let now = *stale.borrow_and_update();
                let updated = this.update(cx, |view, cx| {
                    set_stale(view, now);
                    cx.notify();
                });
                if updated.is_err() || stale.changed().await.is_err() {
                    break;
                }
            }
        });
        Self {
            _data: data,
            _stale: stale,
        }
    }
}

/// Test feeds: records every subscription and hands the test its sending ends.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;

    use tokio::sync::mpsc::UnboundedSender;

    use super::*;

    pub struct Sub<T> {
        pub data: UnboundedSender<T>,
        pub stale: watch::Sender<bool>,
    }

    impl<T> Sub<T> {
        /// The panel dropped this subscription.
        pub fn is_closed(&self) -> bool {
            self.data.is_closed()
        }
    }

    #[derive(Default)]
    pub struct FakeFeeds {
        pub books: RefCell<Vec<(BookParams, Sub<RawBook>)>>,
        pub trades: RefCell<Vec<(String, Sub<Vec<RawTrade>>)>>,
        pub ctxs: RefCell<Vec<(CtxCoin, Sub<AssetCtx>)>>,
    }

    fn stream<T>() -> (Sub<T>, Stream<T>) {
        let (data_tx, data) = unbounded_channel();
        let (stale_tx, stale) = watch::channel(false);
        (
            Sub {
                data: data_tx,
                stale: stale_tx,
            },
            Stream { data, stale },
        )
    }

    impl Feeds for FakeFeeds {
        fn l2_book(&self, params: &BookParams) -> Stream<RawBook> {
            let (sub, stream) = stream();
            self.books.borrow_mut().push((params.clone(), sub));
            stream
        }

        fn trades(&self, coin: &str) -> Stream<Vec<RawTrade>> {
            let (sub, stream) = stream();
            self.trades.borrow_mut().push((coin.to_owned(), sub));
            stream
        }

        fn asset_ctx(&self, coin: &CtxCoin) -> Stream<AssetCtx> {
            let (sub, stream) = stream();
            self.ctxs.borrow_mut().push((coin.clone(), sub));
            stream
        }
    }
}
