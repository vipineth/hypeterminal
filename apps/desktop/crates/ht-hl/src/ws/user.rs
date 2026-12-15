//! One account's streams: the frames the web's account views subscribe to. The payloads reuse
//! `ht_core::wire_account`, so what decodes here is what the account math reads.

use ht_core::wire_account::{
    ActiveAssetData, AllDexsClearinghouseState, FrontendOpenOrder, HistoricalOrder,
    SpotClearinghouseState, TwapState, UserFill, UserFundingsEvent, WebData3UserState,
};
use serde::{Deserialize, Serialize};

/// The `dex` the web passes to `openOrders` for every dex at once.
pub const ALL_DEXS: &str = "ALL_DEXS";

/// `webData3`. Only the user state is read; `perpDexStates` is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebData3 {
    pub user_state: WebData3UserState,
}

/// `spotState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotState {
    pub user: String,
    pub spot_state: SpotClearinghouseState,
}

/// `openOrders`: every open order on `dex`, as `frontendOpenOrders` returns them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenOrders {
    pub dex: String,
    pub user: String,
    pub orders: Vec<FrontendOpenOrder>,
}

/// `userFills`. A snapshot replaces what came before; later frames add new fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserFills {
    pub user: String,
    pub fills: Vec<UserFill>,
    pub is_snapshot: Option<bool>,
}

/// `twapStates`: every running TWAP on `dex`, as `(twapId, state)` pairs. Each frame is the whole
/// set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TwapStates {
    pub dex: String,
    pub user: String,
    pub states: Vec<(u64, TwapState)>,
}

/// `userHistoricalOrders`. A snapshot replaces what came before; later frames add status changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserHistoricalOrders {
    pub user: String,
    pub order_history: Vec<HistoricalOrder>,
    pub is_snapshot: Option<bool>,
}

/// One account's payload on a data channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserData {
    WebData3(WebData3),
    AllDexsClearinghouseState(AllDexsClearinghouseState),
    SpotState(SpotState),
    OpenOrders(OpenOrders),
    UserFills(UserFills),
    UserFundings(UserFundingsEvent),
    TwapStates(TwapStates),
    UserHistoricalOrders(UserHistoricalOrders),
    /// What the account can trade on one coin: leverage, max sizes, available margin.
    /// Boxed: much larger than the other frames' payloads.
    ActiveAssetData(Box<ActiveAssetData>),
}

impl UserData {
    pub fn channel(&self) -> &'static str {
        match self {
            UserData::WebData3(_) => "webData3",
            UserData::AllDexsClearinghouseState(_) => "allDexsClearinghouseState",
            UserData::SpotState(_) => "spotState",
            UserData::OpenOrders(_) => "openOrders",
            UserData::UserFills(_) => "userFills",
            UserData::UserFundings(_) => "userFundings",
            UserData::TwapStates(_) => "twapStates",
            UserData::UserHistoricalOrders(_) => "userHistoricalOrders",
            UserData::ActiveAssetData(_) => "activeAssetData",
        }
    }

    /// The account the frame is for, as the server spells it (lowercase).
    pub fn user(&self) -> &str {
        match self {
            UserData::WebData3(data) => &data.user_state.user,
            UserData::AllDexsClearinghouseState(data) => &data.user,
            UserData::SpotState(data) => &data.user,
            UserData::OpenOrders(data) => &data.user,
            UserData::UserFills(data) => &data.user,
            UserData::UserFundings(data) => &data.user,
            UserData::TwapStates(data) => &data.user,
            UserData::UserHistoricalOrders(data) => &data.user,
            UserData::ActiveAssetData(data) => &data.user,
        }
    }

    pub(crate) fn parse(channel: &str, raw: &str) -> Option<serde_json::Result<Self>> {
        fn data<T: for<'de> Deserialize<'de>>(
            raw: &str,
            wrap: fn(T) -> UserData,
        ) -> serde_json::Result<UserData> {
            serde_json::from_str(raw).map(wrap)
        }
        Some(match channel {
            "webData3" => data(raw, UserData::WebData3),
            "allDexsClearinghouseState" => data(raw, UserData::AllDexsClearinghouseState),
            "spotState" => data(raw, UserData::SpotState),
            "openOrders" => data(raw, UserData::OpenOrders),
            "userFills" => data(raw, UserData::UserFills),
            "userFundings" => data(raw, UserData::UserFundings),
            "twapStates" => data(raw, UserData::TwapStates),
            "userHistoricalOrders" => data(raw, UserData::UserHistoricalOrders),
            "activeAssetData" => data(raw, UserData::ActiveAssetData),
            _ => return None,
        })
    }
}

/// What a user subscription asks for. Field order is the wire order and the dedupe key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum UserSubscription {
    WebData3 {
        user: String,
    },
    AllDexsClearinghouseState {
        user: String,
    },
    SpotState {
        user: String,
    },
    OpenOrders {
        user: String,
        dex: String,
    },
    UserFills {
        user: String,
        #[serde(rename = "aggregateByTime")]
        aggregate_by_time: bool,
    },
    UserFundings {
        user: String,
    },
    TwapStates {
        user: String,
        dex: String,
    },
    UserHistoricalOrders {
        user: String,
    },
    ActiveAssetData {
        user: String,
        coin: String,
    },
}

impl UserSubscription {
    pub(crate) fn method(&self) -> &'static str {
        match self {
            UserSubscription::WebData3 { .. } => "webData3",
            UserSubscription::AllDexsClearinghouseState { .. } => "allDexsClearinghouseState",
            UserSubscription::SpotState { .. } => "spotState",
            UserSubscription::OpenOrders { .. } => "openOrders",
            UserSubscription::UserFills { .. } => "userFills",
            UserSubscription::UserFundings { .. } => "userFundings",
            UserSubscription::TwapStates { .. } => "twapStates",
            UserSubscription::UserHistoricalOrders { .. } => "userHistoricalOrders",
            UserSubscription::ActiveAssetData { .. } => "activeAssetData",
        }
    }

    fn user(&self) -> &str {
        match self {
            UserSubscription::WebData3 { user }
            | UserSubscription::AllDexsClearinghouseState { user }
            | UserSubscription::SpotState { user }
            | UserSubscription::OpenOrders { user, .. }
            | UserSubscription::UserFills { user, .. }
            | UserSubscription::UserFundings { user }
            | UserSubscription::TwapStates { user, .. }
            | UserSubscription::UserHistoricalOrders { user }
            | UserSubscription::ActiveAssetData { user, .. } => user,
        }
    }

    /// The `@nktkas/hyperliquid` filters: same channel and user, for `openOrders` and `twapStates`
    /// the same dex and for `activeAssetData` the same coin.
    pub(crate) fn matches(&self, data: &UserData) -> bool {
        if self.method() != data.channel() || self.user() != data.user() {
            return false;
        }
        match (self, data) {
            (UserSubscription::OpenOrders { dex, .. }, UserData::OpenOrders(orders)) => {
                *dex == orders.dex
            }
            (UserSubscription::TwapStates { dex, .. }, UserData::TwapStates(twaps)) => {
                *dex == twaps.dex
            }
            (UserSubscription::ActiveAssetData { coin, .. }, UserData::ActiveAssetData(data)) => {
                *coin == data.coin
            }
            _ => true,
        }
    }
}

/// Addresses go out lowercase, as the SDK sends them, so frames match by plain equality.
pub(crate) fn wire_user(user: &str) -> String {
    user.to_ascii_lowercase()
}

/// Keeps the newest items of an accumulating stream, like hl-react's `RingBuffer` with the
/// options in `registries/subscription.ts`: an item whose key is already held is ignored, the
/// rest are kept newest first (a stable sort), and anything past `max` is dropped.
#[derive(Debug, Clone)]
pub struct History<T> {
    items: Vec<T>,
    max: usize,
    key: fn(&T) -> String,
    time: fn(&T) -> u64,
}

/// `userFills`: 200 fills keyed by `tid`.
pub const FILLS_MAX: usize = 200;
/// `userFundings`: 500 payments keyed by `time-coin`.
pub const FUNDINGS_MAX: usize = 500;
/// `userHistoricalOrders`: 500 entries keyed by `oid`, newest status time first.
pub const HISTORICAL_ORDERS_MAX: usize = 500;

impl<T> History<T> {
    pub fn new(max: usize, key: fn(&T) -> String, time: fn(&T) -> u64) -> Self {
        Self {
            items: Vec::new(),
            max,
            key,
            time,
        }
    }

    /// A snapshot first clears what was kept, as the web's `useSubscription` does.
    pub fn apply(&mut self, items: Vec<T>, is_snapshot: bool) {
        if is_snapshot {
            self.items.clear();
        }
        let mut changed = false;
        for item in items {
            let key = (self.key)(&item);
            if self.items.iter().any(|held| (self.key)(held) == key) {
                continue;
            }
            self.items.push(item);
            changed = true;
        }
        if !changed {
            return;
        }
        let time = self.time;
        self.items.sort_by_key(|item| std::cmp::Reverse(time(item)));
        self.items.truncate(self.max);
    }

    pub fn items(&self) -> &[T] {
        &self.items
    }
}

pub fn fills_history() -> History<UserFill> {
    History::new(FILLS_MAX, |fill| fill.tid.to_string(), |fill| fill.time)
}

pub fn fundings_history() -> History<ht_core::wire_account::FundingPayment> {
    History::new(
        FUNDINGS_MAX,
        |funding| format!("{}-{}", funding.time, funding.coin),
        |funding| funding.time,
    )
}

/// Keyed by `oid` alone, as the web keys it: an order's first status seen is the one kept.
pub fn historical_orders_history() -> History<HistoricalOrder> {
    History::new(
        HISTORICAL_ORDERS_MAX,
        |entry| entry.order.oid.to_string(),
        |entry| entry.status_timestamp,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history() -> History<(u64, &'static str)> {
        History::new(3, |item| item.1.to_owned(), |item| item.0)
    }

    #[test]
    fn history_keeps_the_newest_first_and_caps_its_size() {
        let mut kept = history();
        kept.apply(vec![(1, "a"), (3, "c")], true);
        kept.apply(vec![(2, "b"), (4, "d")], false);
        assert_eq!(kept.items(), [(4, "d"), (3, "c"), (2, "b")]);
    }

    #[test]
    fn history_ignores_a_key_it_already_holds() {
        let mut kept = history();
        kept.apply(vec![(1, "a")], true);
        kept.apply(vec![(9, "a")], false);
        assert_eq!(kept.items(), [(1, "a")]);
    }

    #[test]
    fn history_keeps_arrival_order_between_equal_times() {
        let mut kept = history();
        kept.apply(vec![(1, "x"), (1, "y"), (1, "z")], true);
        assert_eq!(kept.items(), [(1, "x"), (1, "y"), (1, "z")]);
    }

    #[test]
    fn a_snapshot_replaces_the_history() {
        let mut kept = history();
        kept.apply(vec![(5, "old")], true);
        kept.apply(vec![(1, "new")], true);
        assert_eq!(kept.items(), [(1, "new")]);
    }

    #[test]
    fn frames_match_by_channel_user_and_dex() {
        let orders = |user: &str, dex: &str| {
            UserData::OpenOrders(OpenOrders {
                dex: dex.into(),
                user: user.into(),
                orders: Vec::new(),
            })
        };
        let subscription = UserSubscription::OpenOrders {
            user: wire_user("0xAA00000000000000000000000000000000000001"),
            dex: ALL_DEXS.into(),
        };
        let me = "0xaa00000000000000000000000000000000000001";
        assert!(subscription.matches(&orders(me, ALL_DEXS)));
        assert!(!subscription.matches(&orders(me, "xyz")));
        assert!(!subscription.matches(&orders("0xbb", ALL_DEXS)));
        let spot = UserSubscription::SpotState { user: me.into() };
        assert!(!spot.matches(&orders(me, ALL_DEXS)), "another channel");
        let twaps = |dex: &str| {
            UserData::TwapStates(TwapStates {
                dex: dex.into(),
                user: me.into(),
                states: Vec::new(),
            })
        };
        let twap = UserSubscription::TwapStates {
            user: me.into(),
            dex: ALL_DEXS.into(),
        };
        assert!(twap.matches(&twaps(ALL_DEXS)));
        assert!(!twap.matches(&twaps("xyz")));
    }

    #[test]
    fn a_user_subscription_keys_as_its_own_wire_object() {
        let subscription = super::super::Subscription::User(UserSubscription::SpotState {
            user: wire_user("0xAB00000000000000000000000000000000000002"),
        });
        assert_eq!(
            subscription.key(),
            r#"{"type":"spotState","user":"0xab00000000000000000000000000000000000002"}"#
        );
        assert_eq!(subscription.method(), "spotState");
    }

    #[test]
    fn user_subscriptions_match_the_web_sdk_wire_form() {
        let user = wire_user("0xAbC0000000000000000000000000000000000001");
        let cases = [
            (
                UserSubscription::WebData3 { user: user.clone() },
                r#"{"type":"webData3","user":"0xabc0000000000000000000000000000000000001"}"#,
            ),
            (
                UserSubscription::OpenOrders {
                    user: user.clone(),
                    dex: ALL_DEXS.into(),
                },
                r#"{"type":"openOrders","user":"0xabc0000000000000000000000000000000000001","dex":"ALL_DEXS"}"#,
            ),
            (
                UserSubscription::UserFills {
                    user: user.clone(),
                    aggregate_by_time: true,
                },
                r#"{"type":"userFills","user":"0xabc0000000000000000000000000000000000001","aggregateByTime":true}"#,
            ),
            (
                UserSubscription::TwapStates {
                    user: user.clone(),
                    dex: ALL_DEXS.into(),
                },
                r#"{"type":"twapStates","user":"0xabc0000000000000000000000000000000000001","dex":"ALL_DEXS"}"#,
            ),
            (
                UserSubscription::UserHistoricalOrders { user },
                r#"{"type":"userHistoricalOrders","user":"0xabc0000000000000000000000000000000000001"}"#,
            ),
        ];
        for (subscription, expected) in cases {
            assert_eq!(serde_json::to_string(&subscription).unwrap(), expected);
        }
    }
}
