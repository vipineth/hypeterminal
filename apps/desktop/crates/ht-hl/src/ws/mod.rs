//! One websocket connection shared by every subscription.
//!
//! `WsClient` spawns a single connection task on a tokio runtime and talks to it over channels, so it
//! works from any thread. Identical subscriptions share one server subscription; the server
//! subscription is dropped when the last `Feed` for it is dropped. Every live subscription is re-sent
//! after a reconnect.

mod connection;
pub mod policy;
pub mod types;
pub mod user;

use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc, watch};

use crate::Network;
use connection::{Command, Connection, FeedTx};
use policy::ReconnectPolicy;
use types::{
    ActiveAssetCtx, ActiveSpotAssetCtx, AllDexsAssetCtxs, AllMids, Bbo, Candle, L2Book,
    SpotAssetCtx, Trade, WsData,
};
use user::{UserData, UserSubscription};

/// Connection lifecycle. `Connecting -> Open`; a failure from either goes to `Backoff`, or to
/// `Cooldown` once the attempt limit is spent; both wait, then go back to `Connecting`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Open,
    Backoff { attempt: u32, until: Instant },
    Cooldown { until: Instant },
}

#[derive(Debug, Clone)]
pub struct WsConfig {
    pub url: String,
    pub reconnect: ReconnectPolicy,
    pub connect_timeout: Duration,
    pub ping_interval: Duration,
    pub pong_timeout: Duration,
    pub stale_check_interval: Duration,
    pub stale_threshold: fn(&str) -> Option<Duration>,
    /// Updates a slow reader may fall behind by before the oldest are skipped.
    pub feed_capacity: usize,
}

impl WsConfig {
    pub fn new(network: Network) -> Self {
        Self::with_url(network.ws_url())
    }

    pub fn with_url(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            reconnect: ReconnectPolicy::default(),
            connect_timeout: policy::CONNECT_TIMEOUT,
            ping_interval: policy::PING_INTERVAL,
            pong_timeout: policy::PONG_TIMEOUT,
            stale_check_interval: policy::STALE_CHECK_INTERVAL,
            stale_threshold: policy::stale_threshold,
            feed_capacity: 64,
        }
    }
}

/// What the client asks the server for. Serialized form is the wire `subscription` object and,
/// because field order is fixed, the dedupe key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum Subscription {
    AllMids {
        #[serde(skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    L2Book {
        coin: String,
        #[serde(rename = "nSigFigs")]
        n_sig_figs: Option<u8>,
        mantissa: Option<u8>,
    },
    Trades {
        coin: String,
    },
    Candle {
        coin: String,
        interval: String,
    },
    ActiveAssetCtx {
        coin: String,
    },
    /// Same request as a perp's; the server answers on `activeSpotAssetCtx`.
    #[serde(rename = "activeAssetCtx")]
    ActiveSpotAssetCtx {
        coin: String,
    },
    AllDexsAssetCtxs,
    SpotAssetCtxs,
    Bbo {
        coin: String,
    },
    #[serde(untagged)]
    User(UserSubscription),
}

impl Subscription {
    fn method(&self) -> &'static str {
        match self {
            Subscription::User(user) => user.method(),
            Subscription::AllMids { .. } => "allMids",
            Subscription::L2Book { .. } => "l2Book",
            Subscription::Trades { .. } => "trades",
            Subscription::Candle { .. } => "candle",
            Subscription::ActiveAssetCtx { .. } => "activeAssetCtx",
            Subscription::ActiveSpotAssetCtx { .. } => "activeSpotAssetCtx",
            Subscription::AllDexsAssetCtxs => "allDexsAssetCtxs",
            Subscription::SpotAssetCtxs => "spotAssetCtxs",
            Subscription::Bbo { .. } => "bbo",
        }
    }

    fn key(&self) -> String {
        serde_json::to_string(self).expect("subscription serializes")
    }

    /// Data frames do not echo their subscription. Match them the way `@nktkas/hyperliquid` does,
    /// so two l2Book subscriptions for one coin with different `nSigFigs` both see both books.
    fn matches(&self, data: &WsData) -> bool {
        match (self, data) {
            (Subscription::AllMids { dex }, WsData::AllMids(mids)) => *dex == mids.dex,
            (Subscription::L2Book { coin, .. }, WsData::L2Book(book)) => *coin == book.coin,
            (Subscription::Trades { coin }, WsData::Trades(trades)) => {
                trades.first().is_some_and(|trade| trade.coin == *coin)
            }
            (Subscription::Candle { coin, interval }, WsData::Candle(candle)) => {
                *coin == candle.coin && *interval == candle.interval
            }
            (Subscription::ActiveAssetCtx { coin }, WsData::ActiveAssetCtx(ctx)) => {
                *coin == ctx.coin
            }
            (Subscription::ActiveSpotAssetCtx { coin }, WsData::ActiveSpotAssetCtx(ctx)) => {
                *coin == ctx.coin
            }
            (Subscription::AllDexsAssetCtxs, WsData::AllDexsAssetCtxs(_)) => true,
            (Subscription::SpotAssetCtxs, WsData::SpotAssetCtxs(_)) => true,
            (Subscription::Bbo { coin }, WsData::Bbo(bbo)) => *coin == bbo.coin,
            (Subscription::User(subscription), WsData::User(data)) => subscription.matches(data),
            _ => false,
        }
    }
}

/// The data type a `Feed` yields.
pub trait FeedData: Sized {
    fn from_data(data: WsData) -> Option<Self>;
}

macro_rules! feed_data {
    ($($variant:ident => $type:ty),* $(,)?) => {$(
        impl FeedData for $type {
            fn from_data(data: WsData) -> Option<Self> {
                match data {
                    WsData::$variant(value) => Some(value),
                    _ => None,
                }
            }
        }
    )*};
}

feed_data! {
    AllMids => AllMids,
    L2Book => L2Book,
    Trades => Vec<Trade>,
    Candle => Candle,
    ActiveAssetCtx => ActiveAssetCtx,
    ActiveSpotAssetCtx => ActiveSpotAssetCtx,
    AllDexsAssetCtxs => AllDexsAssetCtxs,
    SpotAssetCtxs => Vec<SpotAssetCtx>,
    Bbo => Bbo,
    User => UserData,
}

/// The account streams the web's account views subscribe to, with the web's parameters:
/// `openOrders` and `twapStates` across every dex, `userFills` aggregated by time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UserStream {
    WebData3,
    AllDexsClearinghouseState,
    SpotState,
    OpenOrders,
    UserFills,
    UserFundings,
    TwapStates,
    UserHistoricalOrders,
}

impl UserStream {
    pub const ALL: [UserStream; 8] = [
        UserStream::WebData3,
        UserStream::AllDexsClearinghouseState,
        UserStream::SpotState,
        UserStream::OpenOrders,
        UserStream::UserFills,
        UserStream::UserFundings,
        UserStream::TwapStates,
        UserStream::UserHistoricalOrders,
    ];
}

/// A live subscription. Dropping the last `Feed` for a subscription unsubscribes it.
///
/// `recv` returning `None` means the client shut down, or the subscription was refused because
/// `policy::MAX_TRACKED_KEYS` distinct subscriptions are already live.
pub struct Feed<T> {
    data: broadcast::Receiver<WsData>,
    stale: watch::Receiver<bool>,
    _release: Release,
    _type: PhantomData<fn() -> T>,
}

impl<T: FeedData> Feed<T> {
    pub async fn recv(&mut self) -> Option<T> {
        loop {
            match self.data.recv().await {
                Ok(data) => return T::from_data(data),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// For threads outside the runtime. Panics if called from async code.
    pub fn blocking_recv(&mut self) -> Option<T> {
        loop {
            match self.data.blocking_recv() {
                Ok(data) => return T::from_data(data),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// The next queued update, if any, without waiting.
    pub fn try_recv(&mut self) -> Option<T> {
        loop {
            match self.data.try_recv() {
                Ok(data) => return T::from_data(data),
                Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    }

    pub fn is_stale(&self) -> bool {
        *self.stale.borrow()
    }

    /// Changes whenever the subscription turns stale or fresh.
    pub fn watch_stale(&self) -> watch::Receiver<bool> {
        self.stale.clone()
    }
}

struct Release {
    key: String,
    id: u64,
    commands: mpsc::UnboundedSender<Command>,
}

impl Drop for Release {
    fn drop(&mut self) {
        let key = std::mem::take(&mut self.key);
        self.commands
            .send(Command::Release { key, id: self.id })
            .ok();
    }
}

pub struct WsClient {
    commands: mpsc::UnboundedSender<Command>,
    state: watch::Receiver<ConnectionState>,
    next_feed_id: AtomicU64,
    feed_capacity: usize,
}

impl WsClient {
    pub fn new(runtime: &Handle, network: Network) -> Self {
        Self::with_config(runtime, WsConfig::new(network))
    }

    pub fn with_config(runtime: &Handle, config: WsConfig) -> Self {
        let (commands, command_rx) = mpsc::unbounded_channel();
        let (state_tx, state) = watch::channel(ConnectionState::Connecting);
        let feed_capacity = config.feed_capacity;
        runtime.spawn(Connection::new(config, command_rx, state_tx).run());
        Self {
            commands,
            state,
            next_feed_id: AtomicU64::new(0),
            feed_capacity,
        }
    }

    pub fn state(&self) -> ConnectionState {
        *self.state.borrow()
    }

    pub fn watch_state(&self) -> watch::Receiver<ConnectionState> {
        self.state.clone()
    }

    /// Drops the socket and reconnects, re-sending every live subscription.
    pub fn reconnect(&self) {
        self.commands.send(Command::Reconnect).ok();
    }

    pub fn all_mids(&self, dex: Option<&str>) -> Feed<AllMids> {
        self.subscribe(Subscription::AllMids {
            dex: dex.map(str::to_owned),
        })
    }

    pub fn l2_book(
        &self,
        coin: &str,
        n_sig_figs: Option<u8>,
        mantissa: Option<u8>,
    ) -> Feed<L2Book> {
        self.subscribe(Subscription::L2Book {
            coin: coin.to_owned(),
            n_sig_figs,
            mantissa,
        })
    }

    pub fn trades(&self, coin: &str) -> Feed<Vec<Trade>> {
        self.subscribe(Subscription::Trades {
            coin: coin.to_owned(),
        })
    }

    pub fn candle(&self, coin: &str, interval: &str) -> Feed<Candle> {
        self.subscribe(Subscription::Candle {
            coin: coin.to_owned(),
            interval: interval.to_owned(),
        })
    }

    /// A perp's live context, main dex or builder dex (`xyz:XYZ100`).
    pub fn active_asset_ctx(&self, coin: &str) -> Feed<ActiveAssetCtx> {
        self.subscribe(Subscription::ActiveAssetCtx {
            coin: coin.to_owned(),
        })
    }

    /// A spot pair's live context. `coin` is the pair's API name: `PURR/USDC` or `@<index>`. The
    /// server refuses `@0`, the form the web uses for PURR/USDC.
    pub fn active_spot_asset_ctx(&self, coin: &str) -> Feed<ActiveSpotAssetCtx> {
        self.subscribe(Subscription::ActiveSpotAssetCtx {
            coin: coin.to_owned(),
        })
    }

    pub fn all_dexs_asset_ctxs(&self) -> Feed<AllDexsAssetCtxs> {
        self.subscribe(Subscription::AllDexsAssetCtxs)
    }

    pub fn spot_asset_ctxs(&self) -> Feed<Vec<SpotAssetCtx>> {
        self.subscribe(Subscription::SpotAssetCtxs)
    }

    pub fn bbo(&self, coin: &str) -> Feed<Bbo> {
        self.subscribe(Subscription::Bbo {
            coin: coin.to_owned(),
        })
    }

    /// What `user` can trade on `coin` (`activeAssetData`), the order form's margin source.
    pub fn active_asset_data(&self, user: &str, coin: &str) -> Feed<UserData> {
        self.subscribe(Subscription::User(UserSubscription::ActiveAssetData {
            user: user::wire_user(user),
            coin: coin.to_owned(),
        }))
    }

    /// One account's stream. `user` may be checksummed; it goes out lowercase.
    pub fn user_stream(&self, user: &str, stream: UserStream) -> Feed<UserData> {
        let user = user::wire_user(user);
        self.subscribe(Subscription::User(match stream {
            UserStream::WebData3 => UserSubscription::WebData3 { user },
            UserStream::AllDexsClearinghouseState => {
                UserSubscription::AllDexsClearinghouseState { user }
            }
            UserStream::SpotState => UserSubscription::SpotState { user },
            UserStream::OpenOrders => UserSubscription::OpenOrders {
                user,
                dex: user::ALL_DEXS.into(),
            },
            UserStream::UserFills => UserSubscription::UserFills {
                user,
                aggregate_by_time: true,
            },
            UserStream::UserFundings => UserSubscription::UserFundings { user },
            UserStream::TwapStates => UserSubscription::TwapStates {
                user,
                dex: user::ALL_DEXS.into(),
            },
            UserStream::UserHistoricalOrders => UserSubscription::UserHistoricalOrders { user },
        }))
    }

    fn subscribe<T: FeedData>(&self, subscription: Subscription) -> Feed<T> {
        let id = self.next_feed_id.fetch_add(1, Ordering::Relaxed);
        let (data_tx, data) = broadcast::channel(self.feed_capacity);
        let (stale_tx, stale) = watch::channel(false);
        let key = subscription.key();
        self.commands
            .send(Command::Add {
                key: key.clone(),
                subscription,
                feed: FeedTx {
                    id,
                    data: data_tx,
                    stale: stale_tx,
                },
            })
            .ok();
        Feed {
            data,
            stale,
            _release: Release {
                key,
                id,
                commands: self.commands.clone(),
            },
            _type: PhantomData,
        }
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.commands.send(Command::Shutdown).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_wire_form_matches_the_web_sdk() {
        let cases = [
            (Subscription::AllMids { dex: None }, r#"{"type":"allMids"}"#),
            (
                Subscription::L2Book {
                    coin: "BTC".into(),
                    n_sig_figs: None,
                    mantissa: None,
                },
                r#"{"type":"l2Book","coin":"BTC","nSigFigs":null,"mantissa":null}"#,
            ),
            (
                Subscription::Trades { coin: "BTC".into() },
                r#"{"type":"trades","coin":"BTC"}"#,
            ),
            (
                Subscription::Candle {
                    coin: "BTC".into(),
                    interval: "1m".into(),
                },
                r#"{"type":"candle","coin":"BTC","interval":"1m"}"#,
            ),
            (
                Subscription::ActiveAssetCtx { coin: "BTC".into() },
                r#"{"type":"activeAssetCtx","coin":"BTC"}"#,
            ),
            (
                Subscription::ActiveSpotAssetCtx {
                    coin: "@107".into(),
                },
                r#"{"type":"activeAssetCtx","coin":"@107"}"#,
            ),
            (
                Subscription::AllDexsAssetCtxs,
                r#"{"type":"allDexsAssetCtxs"}"#,
            ),
            (Subscription::SpotAssetCtxs, r#"{"type":"spotAssetCtxs"}"#),
            (
                Subscription::Bbo { coin: "BTC".into() },
                r#"{"type":"bbo","coin":"BTC"}"#,
            ),
        ];
        for (subscription, expected) in cases {
            assert_eq!(subscription.key(), expected);
        }
    }
}
