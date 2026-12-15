//! The account the bottom panels show, and its live streams. It is the connected trading account,
//! or, with none, an address the user chose to watch read-only. Watching never touches the saved
//! account or the Keychain. Changing who is viewed drops every stream and subscribes afresh.
//!
//! The streams are the web's: `allDexsClearinghouseState`, `spotState` and `webData3` for the
//! ledgers (`use-account-balances.ts`), `openOrders` across every dex, `userFills` aggregated by
//! time, `userFundings` and `userHistoricalOrders`, the last three kept in the web's ring buffers,
//! and `twapStates` across every dex.

pub mod feeds;

use std::rc::Rc;

use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};
use ht_core::account::{AccountState, AccountStreams, build_account_state, parse_account_mode};
use ht_core::signing::Address;
use ht_core::wire_account::{
    AllDexsClearinghouseState, FrontendOpenOrder, FundingPayment, HistoricalOrder, Position,
    SpotClearinghouseState, TwapState, UserFill, WebData3UserState,
};
use ht_hl::ws::UserStream;
use ht_hl::ws::user::{
    History, UserData, fills_history, fundings_history, historical_orders_history,
};

use crate::account::{Account, AccountGlobal, AccountState as Connection};
use crate::feeds::Live;
use feeds::{HlUserFeeds, UserFeeds};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Viewing {
    Nobody,
    Connected(Address),
    /// Read-only: an address the user typed. Not saved.
    Watching(Address),
}

impl Viewing {
    pub fn address(&self) -> Option<Address> {
        match self {
            Viewing::Nobody => None,
            Viewing::Connected(address) | Viewing::Watching(address) => Some(*address),
        }
    }
}

#[derive(Default)]
struct Streams {
    web_data3: Option<WebData3UserState>,
    perp: Option<AllDexsClearinghouseState>,
    spot: Option<SpotClearinghouseState>,
    orders: Option<Vec<FrontendOpenOrder>>,
    fills: Option<History<UserFill>>,
    fundings: Option<History<FundingPayment>>,
    twaps: Option<Vec<(u64, TwapState)>>,
    order_history: Option<History<HistoricalOrder>>,
    stale: [bool; UserStream::ALL.len()],
}

pub struct AccountData {
    account: Option<Entity<Account>>,
    feeds: Option<Rc<dyn UserFeeds>>,
    watching: Option<Address>,
    viewing: Viewing,
    streams: Streams,
    live: Vec<Live>,
    _observe: Option<Subscription>,
}

impl AccountData {
    /// On the app's account and websocket, when the app installed them.
    pub fn for_app(cx: &mut App) -> Entity<Self> {
        let account = cx
            .try_global::<AccountGlobal>()
            .map(|global| global.0.clone());
        let feeds = HlUserFeeds::from_app(cx).map(|feeds| Rc::new(feeds) as Rc<dyn UserFeeds>);
        cx.new(|cx| Self::new(account, feeds, cx))
    }

    pub fn new(
        account: Option<Entity<Account>>,
        feeds: Option<Rc<dyn UserFeeds>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = account
            .as_ref()
            .map(|account| cx.observe(account, |this, _, cx| this.follow(cx)));
        let mut data = Self {
            account,
            feeds,
            watching: None,
            viewing: Viewing::Nobody,
            streams: Streams::default(),
            live: Vec::new(),
            _observe: observe,
        };
        data.follow(cx);
        data
    }

    pub fn viewing(&self) -> Viewing {
        self.viewing
    }

    pub fn watch(&mut self, address: Address, cx: &mut Context<Self>) {
        self.watching = Some(address);
        self.follow(cx);
    }

    pub fn stop_watching(&mut self, cx: &mut Context<Self>) {
        self.watching = None;
        self.follow(cx);
    }

    fn connected(&self, cx: &App) -> Option<Address> {
        match self.account.as_ref()?.read(cx).state() {
            Connection::Connected(connected) => Some(connected.address),
            _ => None,
        }
    }

    /// Resubscribes when who is viewed changed. A connected account replaces a watched one.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let viewing = match self.connected(cx) {
            Some(address) => {
                self.watching = None;
                Viewing::Connected(address)
            }
            None => self.watching.map_or(Viewing::Nobody, Viewing::Watching),
        };
        if viewing == self.viewing {
            return;
        }
        self.viewing = viewing;
        self.streams = Streams::default();
        self.live.clear();
        if let (Some(address), Some(feeds)) = (viewing.address(), self.feeds.clone()) {
            let user = address.to_string();
            self.live = UserStream::ALL
                .iter()
                .enumerate()
                .map(|(index, stream)| {
                    Live::spawn(
                        feeds.stream(&user, *stream),
                        cx,
                        Self::apply,
                        STALE_SETTERS[index],
                    )
                })
                .collect();
        }
        cx.notify();
    }

    fn apply(&mut self, batch: Vec<UserData>) {
        let streams = &mut self.streams;
        for data in batch {
            match data {
                UserData::WebData3(data) => streams.web_data3 = Some(data.user_state),
                UserData::AllDexsClearinghouseState(data) => streams.perp = Some(data),
                UserData::SpotState(data) => streams.spot = Some(data.spot_state),
                UserData::OpenOrders(data) => streams.orders = Some(data.orders),
                UserData::UserFills(data) => streams
                    .fills
                    .get_or_insert_with(fills_history)
                    .apply(data.fills, data.is_snapshot == Some(true)),
                UserData::UserFundings(data) => streams
                    .fundings
                    .get_or_insert_with(fundings_history)
                    .apply(data.fundings, data.is_snapshot == Some(true)),
                UserData::TwapStates(data) => streams.twaps = Some(data.states),
                UserData::UserHistoricalOrders(data) => streams
                    .order_history
                    .get_or_insert_with(historical_orders_history)
                    .apply(data.order_history, data.is_snapshot == Some(true)),
                // Only the order ticket subscribes to it.
                UserData::ActiveAssetData(_) => {}
            }
        }
    }

    fn set_stale<const INDEX: usize>(&mut self, stale: bool) {
        self.streams.stale[INDEX] = stale;
    }

    fn stale(&self, stream: UserStream) -> bool {
        let index = UserStream::ALL
            .iter()
            .position(|s| *s == stream)
            .expect("every stream is listed");
        self.streams.stale[index]
    }

    /// `useAccountState`: loading until all three ledgers arrived, and while any is stale.
    pub fn account_state(&self) -> AccountState {
        let s = &self.streams;
        let (Some(address), Some(perp), Some(spot), Some(web)) =
            (self.viewing.address(), &s.perp, &s.spot, &s.web_data3)
        else {
            return AccountState::Loading;
        };
        if [
            UserStream::AllDexsClearinghouseState,
            UserStream::SpotState,
            UserStream::WebData3,
        ]
        .into_iter()
        .any(|stream| self.stale(stream))
        {
            return AccountState::Loading;
        }
        AccountState::Ready(build_account_state(AccountStreams {
            user: address.to_string(),
            mode: parse_account_mode(web.abstraction.as_deref(), web.dex_abstraction_enabled),
            spot_current: true,
            perp_current: true,
            clearinghouse_states: perp.clearinghouse_states.clone(),
            spot: spot.clone(),
        }))
    }

    /// `useUserPositions`: every non-zero position on every dex, `None` until the ledger arrives.
    pub fn positions(&self) -> Option<Vec<&Position>> {
        let perp = self.streams.perp.as_ref()?;
        Some(
            perp.clearinghouse_states
                .iter()
                .flat_map(|(_, state)| &state.asset_positions)
                .map(|asset| &asset.position)
                .filter(|position| {
                    position
                        .szi
                        .parse::<f64>()
                        .is_ok_and(|size| size.is_finite() && size != 0.0)
                })
                .collect(),
        )
    }

    /// The connected account, when it is the one viewed (never a watched address).
    pub fn connected_address(&self) -> Option<Address> {
        match self.viewing {
            Viewing::Connected(address) => Some(address),
            _ => None,
        }
    }

    pub fn open_orders(&self) -> Option<&[FrontendOpenOrder]> {
        self.streams.orders.as_deref()
    }

    pub fn fills(&self) -> Option<&[UserFill]> {
        self.streams.fills.as_ref().map(History::items)
    }

    pub fn fundings(&self) -> Option<&[FundingPayment]> {
        self.streams.fundings.as_ref().map(History::items)
    }

    /// Running TWAPs as `(twapId, state)`, as the last `twapStates` frame listed them.
    pub fn twap_states(&self) -> Option<&[(u64, TwapState)]> {
        self.streams.twaps.as_deref()
    }

    /// `userHistoricalOrders`, newest status first.
    pub fn order_history(&self) -> Option<&[HistoricalOrder]> {
        self.streams.order_history.as_ref().map(History::items)
    }
}

/// One staleness setter per stream, by its index in `UserStream::ALL`.
const STALE_SETTERS: [fn(&mut AccountData, bool); UserStream::ALL.len()] = [
    AccountData::set_stale::<0>,
    AccountData::set_stale::<1>,
    AccountData::set_stale::<2>,
    AccountData::set_stale::<3>,
    AccountData::set_stale::<4>,
    AccountData::set_stale::<5>,
    AccountData::set_stale::<6>,
    AccountData::set_stale::<7>,
];
