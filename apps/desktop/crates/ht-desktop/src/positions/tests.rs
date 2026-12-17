//! The account panels, headless, on fake account streams built from the web's account fixtures
//! and recorded mainnet frames. Expected rows come from `ht_core` directly, column by column.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::component::dock::DockArea;
use gpui_kit::component::dock::{DockLayout, DockSkin, panel_handle};
use gpui_kit::test::{TestAppContextExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, TestAppContext, Window, div, px, size,
};
use ht_core::account::truncate_decimals;
use ht_core::account::{
    AccountState, AccountStreams, BalanceKind, Balances, Venue, build_account_state,
    build_tp_sl_orders_by_coin, get_balance_decimals, get_balances, get_order_value,
    parse_account_mode,
};
use ht_core::display::{
    Locale, NumInput, NumberOpts, PriceOpts, SignDisplay, TokenOpts, format_number, format_percent,
    format_price, format_token, format_usd,
};
use ht_core::order_plan::{
    DEFAULT_BUILDER_FEE, LimitClose, MarketClose, OrderIntent, PLAN_ID_BYTES, PlanId, PositionTpSl,
    build_plan, default_builder,
};
use ht_core::signing::{Address, PrivateKey};
use ht_core::signing::{CancelAction, CancelWire, L1Action};
use ht_core::wire_account::Position;
use ht_core::wire_account::{
    AllDexsClearinghouseState, FrontendOpenOrder, SpotClearinghouseState, WebData3UserState,
};
use ht_hl::Network;
use ht_hl::agents::AgentGrant;
use ht_hl::exchange::{CancelStatus, ExchangeResponse, OrderStatus};
use ht_hl::ws::UserStream;
use ht_hl::ws::types::{ServerFrame, WsData, parse_frame};
use ht_hl::ws::user::{
    OpenOrders, SpotState, TwapStates, UserData, UserHistoricalOrders, WebData3,
};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

// Not `super::*`: its `gpui_kit::*` would make `#[test]` inside `#[gpui_kit::test]` recurse.
use super::format::{
    clock_duration, date_time, date_time_seconds, duration, liquidation_price, local_offset,
};
use super::{summary, tabs};
use crate::account::keystore::MemoryStore;
use crate::account::{Account, AgentCheck, Approval, CheckResult, Credentials};
use crate::markets::tests::{ctx, fake_model};
use crate::markets::{AssetCtx, Markets, MarketsUpdate};
use crate::store::{SelectedMarket, Store};
use crate::theme;
use crate::trade::fake::FakeExchange;
use crate::trade::{TradeOverlay, Trading};
use crate::user::feeds::UserFeeds;
use crate::user::feeds::fake::FakeUserFeeds;
use crate::user::{AccountData, Viewing};

const WAIT: Duration = Duration::from_secs(2);
const L: Locale = Locale::EnUs;
// Hardhat's dev accounts #0 and #1: keys the whole internet knows. Test use only.
const AGENT_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const ACCOUNT: &str = "0x00000000000000000000000000000000000000aa";
const WATCHED: &str = "0x010461c14e146ac35fe42271bdc1134ee31c703a";
const PLAN: [u8; PLAN_ID_BYTES] = [9; PLAN_ID_BYTES];

/// Approves every agent; the account approved the builder up to the fee it holds.
struct Approves(Option<u32>);

impl AgentCheck for Approves {
    fn check(&self, _: Address, _: Address) -> oneshot::Receiver<CheckResult> {
        let (tx, rx) = oneshot::channel();
        tx.send(Ok(Some(Approval {
            grant: AgentGrant {
                name: Some("HT Desktop".into()),
                valid_until: None,
            },
            max_builder_fee: self.0,
        })))
        .ok();
        rx
    }
}

struct Harness {
    window: AnyWindowHandle,
    feeds: Rc<FakeUserFeeds>,
    data: Entity<AccountData>,
    account: Entity<Account>,
    store: Store,
    exchange: Arc<FakeExchange>,
    trading: Entity<Trading>,
    selected: Entity<SelectedMarket>,
    _markets: mpsc::UnboundedSender<MarketsUpdate>,
}

/// The dock and the trade overlay, as the shell stacks them.
struct Host {
    area: Entity<DockArea>,
    overlay: Entity<TradeOverlay>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(self.area.clone())
            .child(self.overlay.clone())
    }
}

fn open(cx: &mut TestAppContext, name: &str) -> Harness {
    open_on(cx, name, Network::Mainnet)
}

fn open_on(cx: &mut TestAppContext, name: &str, network: Network) -> Harness {
    open_with_builder(cx, name, network, Some(DEFAULT_BUILDER_FEE))
}

fn open_with_builder(
    cx: &mut TestAppContext,
    name: &str,
    network: Network,
    max_builder_fee: Option<u32>,
) -> Harness {
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx);
    });
    let dir = std::env::temp_dir().join(format!(
        "ht-desktop-positions-{name}-{}",
        std::process::id()
    ));
    std::fs::remove_dir_all(&dir).ok();
    let store = Store::in_dir(&dir);
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(MarketsUpdate::Model(fake_model())).unwrap();
    // The web prices positions and balances with the book mid, which arrives in each context.
    let with_mid = |mid: &str, ctx: AssetCtx| AssetCtx {
        mid_px: Some(mid.into()),
        ..ctx
    };
    tx.send(MarketsUpdate::Ctxs(vec![
        (
            "BTC".into(),
            with_mid("66900.5", ctx("100000", "95000", "900")),
        ),
        (
            "ETH".into(),
            with_mid("1990.25", ctx("3000", "3100", "500")),
        ),
        ("SOL".into(), with_mid("131.1", AssetCtx::default())),
    ]))
    .unwrap();
    let markets = cx.new(|cx| Markets::new(rx, cx));
    let selected = cx.new(|_| SelectedMarket::new(store.clone()));
    let exchange = Arc::new(FakeExchange::default());
    let account = cx.new(|cx| {
        Account::new(
            network,
            store.clone(),
            Arc::<MemoryStore>::default(),
            Arc::new(Approves(max_builder_fee)),
            exchange.clone(),
            cx,
        )
    });
    let trading = cx.new(|_| Trading::new(account.clone(), Arc::new(|| PlanId::from_bytes(PLAN))));
    let feeds = Rc::new(FakeUserFeeds::default());
    let data = cx.new(|cx| {
        AccountData::new(
            Some(account.clone()),
            Some(feeds.clone() as Rc<dyn UserFeeds>),
            cx,
        )
    });
    cx.run_until_parked();
    // The shell's arrangement: the account tabs in one dock group, the summary beside them.
    let window = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        let (area, _) = DockSkin::dock_area("account-test", None, window, cx);
        let tabs = tabs(&data, &markets, &selected, Some(&trading), window, cx);
        let summary = panel_handle(summary(&data, &markets, &selected, cx));
        let layout = DockLayout::h_split()
            .child(tabs, Some(px(960.)))
            .child(DockLayout::tabs().panel_view(summary, cx), Some(px(320.)));
        area.update(cx, |area, cx| area.set_center(layout, window, cx));
        let overlay = cx.new(|cx| TradeOverlay::new(trading.clone(), cx));
        let host = cx.new(|_| Host { area, overlay });
        Root::new(host, window, cx)
    });
    Harness {
        window: window.into(),
        feeds,
        data,
        account,
        store,
        exchange,
        trading,
        selected,
        _markets: tx,
    }
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

struct Fixture {
    user: String,
    web: WebData3UserState,
    perp: AllDexsClearinghouseState,
    spot: SpotClearinghouseState,
}

fn fixture(name: &str) -> Fixture {
    let path = repo().join(format!(
        "apps/terminal/src/domain/trade/__fixtures__/account/{name}.json"
    ));
    let json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let user = json["user"].as_str().unwrap().to_lowercase();
    Fixture {
        web: serde_json::from_value(json["webData3UserState"].clone()).unwrap(),
        perp: AllDexsClearinghouseState {
            user: user.clone(),
            clearinghouse_states: serde_json::from_value(json["clearinghouseStates"].clone())
                .unwrap(),
        },
        spot: serde_json::from_value(json["spot"].clone()).unwrap(),
        user,
    }
}

fn recorded_orders() -> OpenOrders {
    let path = repo().join("apps/desktop/crates/ht-hl/tests/fixtures/user/openOrders.jsonl");
    let text = std::fs::read_to_string(path).unwrap();
    let line = text.lines().next().unwrap();
    let ServerFrame::Data(WsData::User(UserData::OpenOrders(orders))) = parse_frame(line).unwrap()
    else {
        panic!("an openOrders frame")
    };
    orders
}

/// The recorded `twapStates` frame: a public address's running 12-hour TWAP on `xyz:XYZ100`.
fn recorded_twaps() -> TwapStates {
    let path = repo().join("apps/desktop/crates/ht-hl/tests/fixtures/user/twapStates.jsonl");
    let text = std::fs::read_to_string(path).unwrap();
    let line = text.lines().next().unwrap();
    let ServerFrame::Data(WsData::User(UserData::TwapStates(twaps))) = parse_frame(line).unwrap()
    else {
        panic!("a twapStates frame")
    };
    twaps
}

/// The recording plus a copy on BTC, a coin the fake model knows, both moved a day or two back so
/// their clocks have run out and the elapsed column reads the total.
fn known_twaps() -> TwapStates {
    let mut twaps = recorded_twaps();
    twaps.states[0].1.timestamp -= 86_400_000;
    let (id, state) = twaps.states[0].clone();
    twaps.states.push((
        id + 1,
        ht_core::wire_account::TwapState {
            coin: "BTC".into(),
            side: "A".into(),
            reduce_only: true,
            timestamp: state.timestamp - 86_400_000,
            ..state
        },
    ));
    twaps
}

impl Harness {
    fn watch(&self, cx: &mut TestAppContext, address: &str) {
        let address = Address::parse(address).unwrap();
        self.data.update(cx, |data, cx| data.watch(address, cx));
        cx.run_until_parked();
    }

    fn send_fixture(&self, cx: &mut TestAppContext, fixture: &Fixture) {
        self.feeds.send(UserData::WebData3(WebData3 {
            user_state: fixture.web.clone(),
        }));
        self.feeds
            .send(UserData::AllDexsClearinghouseState(fixture.perp.clone()));
        self.feeds.send(UserData::SpotState(SpotState {
            user: fixture.user.clone(),
            spot_state: fixture.spot.clone(),
        }));
        self.settle(cx);
    }

    fn settle(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.run_until_parked();
    }

    /// Brings a tab to the front, as a click on its title does.
    fn show(&self, cx: &mut TestAppContext, tab: &str) {
        let title = SharedString::from(format!("tab-{tab}"));
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(title, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn rows(&self, cx: &mut TestAppContext, tab: &str) -> Vec<String> {
        self.show(cx, tab);
        let prefix = format!("{tab}-row-");
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            rows(window, &prefix)
        })
        .unwrap()
    }

    fn label(&self, cx: &mut TestAppContext, id: &str) -> Option<String> {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(SharedString::from(id.to_owned()))
                .and_then(|element| element.label().map(str::to_owned))
        })
        .unwrap()
    }

    fn live_users(&self) -> Vec<Option<String>> {
        UserStream::ALL
            .iter()
            .map(|stream| self.feeds.live(*stream))
            .collect()
    }
}

fn rows(window: &Window, prefix: &str) -> Vec<String> {
    window
        .elements()
        .into_iter()
        .filter(|element| {
            element.path().last().is_some_and(|id| {
                id.to_string()
                    .strip_prefix(prefix)
                    .is_some_and(|index| index.parse::<usize>().is_ok())
            })
        })
        .map(|element| element.label().unwrap().to_owned())
        .collect()
}

/// The visible rows equal the first expected rows, and at least `min` are visible.
fn assert_prefix(shown: &[String], expected: &[String], min: usize) {
    assert!(shown.len() >= min, "only {} rows shown", shown.len());
    assert_eq!(shown, &expected[..shown.len()]);
}

fn usd(value: NumInput, sign: Option<SignDisplay>) -> String {
    format_usd(
        L,
        value,
        NumberOpts {
            sign_display: sign,
            ..NumberOpts::default()
        },
    )
}

fn price(value: NumInput, decimals: u8) -> String {
    format_price(
        L,
        value,
        PriceOpts {
            number: NumberOpts::decimals(decimals),
            trim_zeros: None,
        },
    )
}

fn number(value: &str) -> f64 {
    value.parse().unwrap()
}

#[gpui_kit::test]
async fn without_an_account_every_tab_shows_the_web_prompt(cx: &mut TestAppContext) {
    let h = open(cx, "nobody");
    assert!(h.live_users().iter().all(Option::is_none), "no streams");
    for (tab, text) in [
        ("balances", "Connect your wallet to view balances."),
        ("positions", "Connect your wallet to view positions."),
        ("open-orders", "Connect your wallet to view open orders."),
        (
            "trade-history",
            "Connect your wallet to view trade history.",
        ),
        (
            "funding-history",
            "Connect your wallet to view funding payments.",
        ),
        ("twap", "Connect your wallet to view TWAP orders."),
        (
            "order-history",
            "Connect your wallet to view order history.",
        ),
    ] {
        h.show(cx, tab);
        assert_eq!(
            h.label(cx, &format!("{tab}-message")).as_deref(),
            Some(text)
        );
        assert!(
            h.label(cx, &format!("{tab}-watch-submit")).is_some(),
            "{tab}"
        );
    }
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("summary-message").visible());
    })
    .unwrap();
}

/// `getTabCount`: nothing without an account; while loading, Positions and Open Orders count
/// zero and Balances nothing; once loaded, each counts its data.
#[gpui_kit::test]
async fn tab_titles_count_the_data_like_the_web(cx: &mut TestAppContext) {
    let h = open(cx, "titles");
    let titles = |h: &Harness, cx: &mut TestAppContext| {
        ["balances", "positions", "open-orders", "trade-history"]
            .map(|tab| h.label(cx, &format!("tab-{tab}")).unwrap())
    };
    assert_eq!(
        titles(&h, cx),
        ["Balances", "Positions", "Open Orders", "Trade History"]
    );
    h.watch(cx, WATCHED);
    assert_eq!(
        titles(&h, cx),
        [
            "Balances",
            "Positions (0)",
            "Open Orders (0)",
            "Trade History"
        ]
    );
    let fixture = fixture("mainnet-disabled-main-only");
    h.send_fixture(cx, &fixture);
    let orders = recorded_orders();
    h.feeds.send(UserData::OpenOrders(orders.clone()));
    h.settle(cx);
    let balances = h.rows(cx, "balances");
    let sections = balances
        .iter()
        .filter(|row| *row == "Perpetuals" || *row == "Spot")
        .count();
    assert_eq!(
        titles(&h, cx),
        [
            format!("Balances ({})", balances.len() - sections),
            "Positions (31)".into(),
            format!("Open Orders ({})", orders.orders.len()),
            "Trade History".into(),
        ]
    );
}

#[gpui_kit::test]
async fn positions_rows_read_like_ht_core(cx: &mut TestAppContext) {
    let h = open(cx, "positions");
    h.watch(cx, "0xaf9f722a676230cc44045efe26fe9a85801ca4fa");
    assert_eq!(
        h.label(cx, "positions-message").as_deref(),
        Some("Loading positions...")
    );
    let fixture = fixture("mainnet-disabled-main-only");
    h.send_fixture(cx, &fixture);
    let orders = recorded_orders();
    h.feeds.send(UserData::OpenOrders(orders.clone()));
    h.settle(cx);

    let model = fake_model();
    let mids = [("BTC", "66900.5"), ("ETH", "1990.25"), ("SOL", "131.1")];
    let tpsl = build_tp_sl_orders_by_coin(&orders.orders);
    let expected: Vec<String> = fixture
        .perp
        .clearinghouse_states
        .iter()
        .flat_map(|(_, state)| &state.asset_positions)
        .map(|asset| &asset.position)
        .filter(|p| number(&p.szi) != 0.0)
        .map(|p| {
            let market = model.market(&p.coin);
            let sz = market.map(|m| m.sz_decimals() as u8);
            let pd = market.map(|m| m.price_decimals() as u8);
            let mark = mids
                .iter()
                .find(|(coin, _)| *coin == p.coin)
                .map(|(_, mid)| number(mid));
            // The fake model's perps are named by their coin.
            let name = p.coin.clone();
            let size = format_token(
                L,
                NumInput::Num(number(&p.szi).abs()),
                TokenOpts {
                    number: NumberOpts {
                        decimals: sz,
                        ..NumberOpts::default()
                    },
                    symbol: Some(&p.coin),
                },
            );
            let funding = -number(&p.cum_funding.since_open);
            let funding = (funding != 0.0).then_some(funding);
            let kind = match p.leverage {
                ht_core::wire_account::Leverage::Cross { .. } => "Cross",
                ht_core::wire_account::Leverage::Isolated { .. } => "Isolated",
            };
            let fmt_price = |value: NumInput| match pd {
                Some(pd) => price(value, pd),
                None => format_price(L, value, PriceOpts::default()),
            };
            let info = tpsl
                .iter()
                .find(|(coin, _)| *coin == p.coin)
                .map(|(_, i)| *i);
            let tpsl = match info.map(|i| (i.tp_price, i.sl_price)) {
                Some((Some(tp), Some(sl))) => format!(
                    "{} / {}",
                    fmt_price(NumInput::Num(tp)),
                    fmt_price(NumInput::Num(sl))
                ),
                Some((Some(px), None) | (None, Some(px))) => fmt_price(NumInput::Num(px)),
                _ => "—".into(),
            };
            [
                name,
                format!("{size} ({})", usd(NumInput::Str(&p.position_value), None)),
                format!("{} {kind}", usd(NumInput::Str(&p.margin_used), None)),
                fmt_price(NumInput::Str(&p.entry_px)),
                fmt_price(mark.into()),
                liquidation_price(p.liquidation_px.as_deref(), pd.map(u32::from)),
                usd(funding.into(), Some(SignDisplay::ExceptZero)),
                format!(
                    "{} ({})",
                    usd(
                        NumInput::Num(number(&p.unrealized_pnl)),
                        Some(SignDisplay::ExceptZero)
                    ),
                    format_percent(
                        L,
                        NumInput::Str(&p.return_on_equity),
                        NumberOpts::decimals(1)
                    )
                ),
                tpsl,
                "Close".into(),
            ]
            .join(" | ")
        })
        .collect();
    assert_eq!(expected.len(), 31);
    let shown = h.rows(cx, "positions");
    assert_prefix(&shown, &expected, 3);
    // Pinned by hand: BTC short of 6.8458 at 3 size decimals, marked at the BTC mid.
    assert!(
        shown[0].starts_with("BTC | 6.846 BTC ($457.99K) | $22.90K Cross | $66,975 | $66,900.5 | "),
        "{}",
        shown[0]
    );
    assert_eq!(
        h.label(cx, "tab-positions").as_deref(),
        Some("Positions (31)")
    );
    assert_eq!(
        h.label(cx, "positions-caption").as_deref(),
        Some("31 positions")
    );
}

#[gpui_kit::test]
async fn open_orders_rows_read_like_ht_core(cx: &mut TestAppContext) {
    let h = open(cx, "orders");
    h.watch(cx, "0xaf9f722a676230cc44045efe26fe9a85801ca4fa");
    let orders = recorded_orders();
    h.feeds.send(UserData::OpenOrders(orders.clone()));
    h.settle(cx);
    let model = fake_model();
    let expected: Vec<String> = orders
        .orders
        .iter()
        .map(|order: &FrontendOpenOrder| {
            let decimals = model.coin_decimals(&order.coin);
            let kind = match (order.order_type.as_str(), order.reduce_only) {
                ("Limit", false) => "Limit".to_owned(),
                ("Limit", true) => "Limit RO".to_owned(),
                (other, _) => panic!("the recording holds only limit orders, not {other}"),
            };
            let size = format_token(
                L,
                NumInput::Str(&order.orig_sz),
                TokenOpts {
                    number: NumberOpts {
                        decimals: decimals.map(|d| d.sz_decimals as u8),
                        ..NumberOpts::default()
                    },
                    symbol: Some(&order.coin),
                },
            );
            [
                date_time(order.timestamp, local_offset(order.timestamp)),
                order.coin.clone(),
                kind,
                format_price(
                    L,
                    NumInput::Str(&order.limit_px),
                    PriceOpts {
                        number: NumberOpts {
                            decimals: decimals.map(|d| d.price_decimals as u8),
                            ..NumberOpts::default()
                        },
                        trim_zeros: None,
                    },
                ),
                format!("{size} ({})", usd(get_order_value(order).into(), None)),
                order.trigger_condition.clone(),
                "Cancel".into(),
            ]
            .join(" | ")
        })
        .collect();
    let shown = h.rows(cx, "open-orders");
    assert_prefix(&shown, &expected, 3);
    // Pinned by hand: STRK is not in the fake model, so price and size fall back to the
    // formatters' defaults (2 and 5 decimals), and $5,080.21 is under the compact threshold.
    assert!(
        shown[0]
            .ends_with(" | STRK | Limit | $0.04 | 118,891.00000 STRK ($5,080.21) | N/A | Cancel"),
        "{}",
        shown[0]
    );
    let count = orders.orders.len();
    assert_eq!(
        h.label(cx, "tab-open-orders"),
        Some(format!("Open Orders ({count})"))
    );
}

#[gpui_kit::test]
async fn twap_rows_read_like_ht_core(cx: &mut TestAppContext) {
    let h = open(cx, "twap");
    h.watch(cx, WATCHED);
    h.show(cx, "twap");
    assert_eq!(
        h.label(cx, "twap-message").as_deref(),
        Some("Loading TWAP orders...")
    );
    let twaps = known_twaps();
    h.feeds.send(UserData::TwapStates(twaps.clone()));
    h.settle(cx);
    let model = fake_model();
    let mut states = twaps.states.clone();
    states.sort_by_key(|(_, state)| std::cmp::Reverse(state.timestamp));
    let expected: Vec<String> = states
        .iter()
        .map(|(_, state)| {
            let market = model.market(&state.coin);
            let sz = NumberOpts {
                decimals: market.map(|m| m.sz_decimals() as u8),
                ..NumberOpts::default()
            };
            let avg = number(&state.executed_ntl) / number(&state.executed_sz);
            [
                super::rows::asset_name(&model, &state.coin),
                format_number(L, NumInput::Num(number(&state.sz)), sz),
                format_number(L, NumInput::Num(number(&state.executed_sz)), sz),
                format_price(
                    L,
                    NumInput::Num(avg),
                    PriceOpts {
                        number: NumberOpts {
                            decimals: market.map(|m| m.price_decimals() as u8),
                            ..NumberOpts::default()
                        },
                        trim_zeros: None,
                    },
                ),
                format!(
                    "{} / {}",
                    clock_duration(state.minutes * 60_000),
                    duration(state.minutes)
                ),
                if state.reduce_only { "Yes" } else { "No" }.into(),
                date_time_seconds(state.timestamp, local_offset(state.timestamp)),
                "Cancel".into(),
            ]
            .join(" | ")
        })
        .collect();
    assert_eq!(h.rows(cx, "twap"), expected);
    // Pinned by hand: the recorded 12-hour TWAP of 15 had bought 4.341 at $26,045.22 on average;
    // the unknown coin falls back to the formatters' defaults.
    assert!(
        expected[0].starts_with("xyz:XYZ100 | 15 | 4.341 | $26,045.22 | 12:00:00 / 12h | No | "),
        "{}",
        expected[0]
    );
    assert_eq!(h.label(cx, "twap-caption").as_deref(), Some("2 active"));
    assert_eq!(h.label(cx, "tab-twap").as_deref(), Some("TWAP (2)"));
    assert!(
        !h.exists(cx, &format!("cancel-twap-{}", states[0].0)),
        "a watched TWAP offers no cancel"
    );
    h.feeds.send(UserData::TwapStates(TwapStates {
        states: Vec::new(),
        ..twaps
    }));
    h.settle(cx);
    assert_eq!(
        h.label(cx, "twap-message").as_deref(),
        Some("No active TWAP orders.")
    );
    assert_eq!(h.label(cx, "tab-twap").as_deref(), Some("TWAP (0)"));
}

fn recorded_history() -> Vec<UserHistoricalOrders> {
    let path =
        repo().join("apps/desktop/crates/ht-hl/tests/fixtures/user/userHistoricalOrders.jsonl");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| {
            let ServerFrame::Data(WsData::User(UserData::UserHistoricalOrders(history))) =
                parse_frame(line).unwrap()
            else {
                panic!("a userHistoricalOrders frame")
            };
            history
        })
        .collect()
}

#[gpui_kit::test]
async fn order_history_rows_read_like_ht_core(cx: &mut TestAppContext) {
    let h = open(cx, "order-history");
    h.watch(cx, WATCHED);
    h.show(cx, "order-history");
    assert_eq!(
        h.label(cx, "order-history-message").as_deref(),
        Some("Loading order history...")
    );
    let frames = recorded_history();
    for frame in &frames {
        h.feeds.send(UserData::UserHistoricalOrders(frame.clone()));
    }
    h.settle(cx);
    // The web's ring buffer: one entry per oid, the first seen kept, newest status first.
    let mut kept: Vec<&ht_core::wire_account::HistoricalOrder> = Vec::new();
    for entry in frames.iter().flat_map(|frame| &frame.order_history) {
        if !kept.iter().any(|held| held.order.oid == entry.order.oid) {
            kept.push(entry);
        }
    }
    kept.sort_by_key(|entry| std::cmp::Reverse(entry.status_timestamp));
    let model = fake_model();
    let expected: Vec<String> = kept
        .iter()
        .take(200)
        .map(|entry| {
            let order = &entry.order;
            let decimals = model.coin_decimals(&order.coin);
            [
                date_time(order.timestamp, local_offset(order.timestamp)),
                super::rows::asset_name(&model, &order.coin),
                super::rows::capitalize(&order.order_type),
                format_price(
                    L,
                    NumInput::Str(&order.limit_px),
                    PriceOpts {
                        number: NumberOpts {
                            decimals: decimals.map(|d| d.price_decimals as u8),
                            ..NumberOpts::default()
                        },
                        trim_zeros: None,
                    },
                ),
                format_token(
                    L,
                    NumInput::Str(&order.orig_sz),
                    TokenOpts {
                        number: NumberOpts {
                            decimals: decimals.map(|d| d.sz_decimals as u8),
                            ..NumberOpts::default()
                        },
                        symbol: None,
                    },
                ),
                super::rows::capitalize(super::rows::order_history_status(&entry.status)),
                date_time(entry.status_timestamp, local_offset(entry.status_timestamp)),
            ]
            .join(" | ")
        })
        .collect();
    let shown = h.rows(cx, "order-history");
    assert_prefix(&shown, &expected, 3);
    assert_eq!(
        h.label(cx, "order-history-caption"),
        Some(format!("{} orders", expected.len()))
    );
    assert_eq!(
        h.label(cx, "tab-order-history").as_deref(),
        Some("Order History"),
        "the web counts no history"
    );
}

#[test]
fn order_history_words_read_like_the_web() {
    use super::rows::{capitalize, order_history_status};
    assert_eq!(capitalize("filled"), "Filled");
    assert_eq!(capitalize("Stop Market"), "Stop Market");
    assert_eq!(capitalize("reduceOnlyCanceled"), "ReduceOnlyCanceled");
    assert_eq!(
        capitalize(order_history_status("outcomeSettledCanceled")),
        "Canceled: Market Settled"
    );
}

#[gpui_kit::test]
async fn balances_rows_read_like_ht_core(cx: &mut TestAppContext) {
    let h = open(cx, "balances");
    h.watch(cx, "0x8c60f23b6466768b42c31395055d7a8deba5f3e4");
    h.show(cx, "balances");
    assert_eq!(
        h.label(cx, "balances-message").as_deref(),
        Some("Loading balances...")
    );
    let fixture = fixture("mainnet-unified-0x8c60");
    h.send_fixture(cx, &fixture);
    let model = fake_model();
    let account = AccountState::Ready(build_account_state(AccountStreams {
        user: fixture.user.clone(),
        mode: parse_account_mode(
            fixture.web.abstraction.as_deref(),
            fixture.web.dex_abstraction_enabled,
        ),
        spot_current: true,
        perp_current: true,
        clearinghouse_states: fixture.perp.clearinghouse_states.clone(),
        spot: fixture.spot.clone(),
    }));
    let Balances::Ready {
        perp,
        spot,
        total_usd,
        ..
    } = get_balances(&account, model.dexes(), false, true, None)
    else {
        panic!("ready")
    };
    let row_text = |row: &ht_core::account::BalanceRow| {
        let decimals = get_balance_decimals(
            row,
            model.token_named(&row.asset).map(|token| token.sz_decimals),
        ) as u8;
        let amount = |value: NumInput| {
            format_token(
                L,
                value,
                TokenOpts {
                    number: NumberOpts::decimals(decimals),
                    symbol: None,
                },
            )
        };
        let has_available = row.available.as_deref().is_some_and(|v| number(v) > 0.0);
        let mut actions = Vec::new();
        if let Some(route) = row.transfer.as_ref().filter(|_| has_available) {
            actions.push(if route.to == Venue::Spot {
                "To Spot"
            } else {
                "To Perp"
            });
        }
        if has_available && row.kind == BalanceKind::Spot {
            actions.push("Swap");
        }
        if has_available && row.can_send {
            actions.push("Send");
        }
        [
            row.asset.clone(),
            amount(row.available.as_deref().into()),
            amount(NumInput::Str(&row.total)),
            usd(NumInput::Str(&row.usd_value), None),
            "—".into(),
            actions.join(" "),
        ]
        .join(" | ")
    };
    let mut expected = Vec::new();
    if !perp.is_empty() {
        expected.push("Perpetuals".to_owned());
        expected.extend(perp.iter().map(row_text));
    }
    expected.push("Spot".to_owned());
    expected.extend(spot.iter().map(row_text));
    let shown = h.rows(cx, "balances");
    assert_eq!(shown, expected);
    assert!(
        shown.iter().any(|row| row.starts_with("USDC | ")),
        "{shown:?}"
    );
    assert_eq!(
        h.label(cx, "balances-caption"),
        Some(usd(NumInput::Str(&total_usd), None))
    );
    // The summary reads the same account.
    assert!(h.label(cx, "summary-spot").unwrap().starts_with("Spot $"));
}

#[gpui_kit::test]
async fn watching_resubscribes_and_never_saves_an_account(cx: &mut TestAppContext) {
    let h = open(cx, "watch");
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("positions-watch-address", cx);
        window.input("not an address", cx);
        window.click("positions-watch-submit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        h.label(cx, "positions-watch-error").as_deref(),
        Some("Enter an address: 0x and 40 hex digits.")
    );
    assert!(h.live_users().iter().all(Option::is_none));

    cx.update_window(h.window, |_, window, cx| {
        window.click("positions-watch-address", cx);
        window.press("cmd-a", cx);
        window.input("0x010461C14e146AC35fE42271BDc1134ee31C703A", cx);
        window.click("positions-watch-submit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        h.data.read_with(cx, |data, _| data.viewing()),
        Viewing::Watching(Address::parse(WATCHED).unwrap())
    );
    assert!(
        h.live_users()
            .iter()
            .all(|user| user.as_deref() == Some(WATCHED))
    );
    assert_eq!(
        h.label(cx, "positions-viewing").as_deref(),
        Some("Watching 0x0104…703a · read-only")
    );
    assert_eq!(h.store.load().account, None, "watching saves nothing");

    let other = "0xaf9f722a676230cc44045efe26fe9a85801ca4fa";
    h.watch(cx, other);
    assert!(
        h.live_users()
            .iter()
            .all(|user| user.as_deref() == Some(other))
    );
    let streams = UserStream::ALL.len();
    let subs = h.feeds.subs.borrow();
    assert_eq!(subs.len(), 2 * streams);
    assert!(subs[..streams].iter().all(|(_, _, sub)| sub.is_closed()));
    drop(subs);

    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("positions-watch-stop", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(h.live_users().iter().all(Option::is_none));
    assert_eq!(
        h.label(cx, "positions-message").as_deref(),
        Some("Connect your wallet to view positions.")
    );
}

#[gpui_kit::test]
async fn connecting_an_account_replaces_the_watched_one(cx: &mut TestAppContext) {
    let h = open(cx, "connect");
    h.watch(cx, WATCHED);
    assert!(
        h.live_users()
            .iter()
            .all(|user| user.as_deref() == Some(WATCHED))
    );

    h.account.update(cx, |account, cx| {
        account.connect(
            Credentials::ApiWallet {
                address: ACCOUNT.into(),
                key: zeroize::Zeroizing::new(AGENT_KEY.to_owned()),
            },
            cx,
        )
    });
    cx.run_until_parked();
    let connected = Address::parse(ACCOUNT).unwrap();
    assert_ne!(
        connected,
        PrivateKey::from_hex(AGENT_KEY).unwrap().address()
    );
    assert_eq!(
        h.data.read_with(cx, |data, _| data.viewing()),
        Viewing::Connected(connected)
    );
    assert!(
        h.live_users()
            .iter()
            .all(|user| user.as_deref() == Some(ACCOUNT))
    );
    assert_eq!(h.label(cx, "positions-viewing"), None);

    h.account.update(cx, |account, cx| account.disconnect(cx));
    cx.run_until_parked();
    assert_eq!(
        h.data.read_with(cx, |data, _| data.viewing()),
        Viewing::Nobody
    );
    assert!(h.live_users().iter().all(Option::is_none));
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("summary-message").visible());
    })
    .unwrap();
    cx.wait_for(h.window, WAIT, |window, _| {
        window.try_find("positions-watch-address").is_some()
    })
    .await;
}

#[gpui_kit::test]
async fn histories_keep_the_web_ring_buffers(cx: &mut TestAppContext) {
    let h = open(cx, "history");
    h.watch(cx, WATCHED);
    let path = repo().join("apps/desktop/crates/ht-hl/tests/fixtures/user/userFills.jsonl");
    let text = std::fs::read_to_string(path).unwrap();
    let mut fills = 0;
    for line in text.lines() {
        let ServerFrame::Data(WsData::User(data)) = parse_frame(line).unwrap() else {
            panic!("a userFills frame")
        };
        if let UserData::UserFills(event) = &data {
            fills += event.fills.len();
        }
        h.feeds.send(data);
    }
    h.settle(cx);
    h.show(cx, "trade-history");
    assert_eq!(
        h.label(cx, "trade-history-caption"),
        Some(format!("{fills} trades"))
    );
    let shown = h.rows(cx, "trade-history");
    let mut history = ht_hl::ws::user::fills_history();
    for line in text.lines() {
        if let ServerFrame::Data(WsData::User(UserData::UserFills(event))) =
            parse_frame(line).unwrap()
        {
            history.apply(event.fills, event.is_snapshot == Some(true));
        }
    }
    let model = fake_model();
    let mut kept: Vec<_> = history.items().iter().take(200).collect();
    kept.sort_by_key(|fill| std::cmp::Reverse(fill.time));
    let expected: Vec<String> = kept
        .iter()
        .map(|fill| {
            let decimals = model.coin_decimals(&fill.coin);
            let pnl = number(&fill.closed_pnl);
            [
                super::rows::asset_name(&model, &fill.coin),
                match fill.liquidation {
                    Some(_) => "LIQUIDATED".into(),
                    None => fill.dir.to_uppercase(),
                },
                format_price(
                    L,
                    NumInput::Str(&fill.px),
                    PriceOpts {
                        number: NumberOpts {
                            decimals: decimals.map(|d| d.price_decimals as u8),
                            ..NumberOpts::default()
                        },
                        trim_zeros: None,
                    },
                ),
                format_number(
                    L,
                    NumInput::Str(&fill.sz),
                    NumberOpts {
                        decimals: decimals.map(|d| d.sz_decimals as u8),
                        ..NumberOpts::default()
                    },
                ),
                format_token(
                    L,
                    NumInput::Str(&fill.fee),
                    TokenOpts {
                        number: NumberOpts::default(),
                        symbol: Some(&fill.fee_token),
                    },
                ),
                if pnl == 0.0 {
                    "-".into()
                } else {
                    usd(NumInput::Num(pnl), Some(SignDisplay::ExceptZero))
                },
                super::format::date_time_short(fill.time, local_offset(fill.time)),
            ]
            .join(" | ")
        })
        .collect();
    assert_prefix(&shown, &expected, 3);
    assert!(
        shown[0]
            .split(" | ")
            .nth(1)
            .unwrap()
            .chars()
            .all(|c| !c.is_lowercase()),
        "the direction reads upper case: {}",
        shown[0]
    );
    // The time links out; the driver never clicks it.
    assert!(h.exists(cx, &format!("explorer-{}", kept[0].hash)));
    assert_eq!(
        super::rows::explorer_tx_url(&kept[0].hash),
        format!("https://arbiscan.io/tx/{}", kept[0].hash)
    );
    h.show(cx, "funding-history");
    assert_eq!(
        h.label(cx, "funding-history-message").as_deref(),
        Some("Loading funding history...")
    );
}

// Row actions: they write through `Trading` on the connected account only.

impl Harness {
    /// Connects the API wallet, then sends a mainnet account's positions and recorded orders as
    /// if they were its own.
    fn connect_with_positions(&self, cx: &mut TestAppContext, orders: OpenOrders) -> Fixture {
        self.account.update(cx, |account, cx| {
            account.connect(
                Credentials::ApiWallet {
                    address: ACCOUNT.into(),
                    key: zeroize::Zeroizing::new(AGENT_KEY.to_owned()),
                },
                cx,
            )
        });
        cx.run_until_parked();
        let fixture = fixture("mainnet-disabled-main-only");
        self.send_fixture(cx, &fixture);
        self.feeds.send(UserData::OpenOrders(orders));
        self.settle(cx);
        fixture
    }

    fn click(&self, cx: &mut TestAppContext, id: &str) {
        let id = SharedString::from(id.to_owned());
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Clicks `id` inside `tab`'s row `index`, for ids that repeat across rows.
    fn click_in(&self, cx: &mut TestAppContext, (tab, index): (&str, usize), id: &str) {
        let row = gpui_kit::ElementId::from((SharedString::from(format!("{tab}-row")), index));
        let id = SharedString::from(id.to_owned());
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.within(row).click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn fill(&self, cx: &mut TestAppContext, id: &str, text: &str) {
        let id = SharedString::from(id.to_owned());
        let text = text.to_owned();
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.press("cmd-a", cx);
            window.press("backspace", cx);
            window.input(&text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Lets a closing dialog play out its exit transition and unmount.
    fn finish_transitions(&self, cx: &mut TestAppContext) {
        for _ in 0..3 {
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.update_window(self.window, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }
    }

    fn key(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn exists(&self, cx: &mut TestAppContext, id: &str) -> bool {
        self.label(cx, id).is_some()
            || cx
                .update_window(self.window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(SharedString::from(id.to_owned())).is_some()
                })
                .unwrap()
    }

    fn toasts(&self, cx: &mut TestAppContext) -> Vec<String> {
        let toasts = self.trading.read_with(cx, |t, cx| t.toasts(cx));
        toasts.iter().map(crate::trade::toast_label).collect()
    }

    fn sent(&self) -> Vec<L1Action> {
        self.exchange
            .sent()
            .into_iter()
            .map(|sent| sent.action)
            .collect()
    }
}

fn btc_position(fixture: &Fixture) -> Position {
    fixture
        .perp
        .clearinghouse_states
        .iter()
        .flat_map(|(_, state)| &state.asset_positions)
        .map(|asset| asset.position.clone())
        .find(|p| p.coin == "BTC")
        .unwrap()
}

fn planned(intent: &OrderIntent) -> L1Action {
    let model = fake_model();
    build_plan(model.market("BTC").unwrap(), intent)
        .unwrap()
        .into_action(&PlanId::from_bytes(PLAN), Some(default_builder()))
}

fn filled() -> ExchangeResponse {
    ExchangeResponse::Order(vec![OrderStatus::Filled {
        total_sz: "6.8458".into(),
        avg_px: "66901".into(),
        oid: 1,
        cloid: None,
    }])
}

fn known_orders() -> OpenOrders {
    let model = fake_model();
    let mut orders = recorded_orders();
    orders
        .orders
        .retain(|order| model.market(&order.coin).is_some());
    assert!(
        !orders.orders.is_empty(),
        "the recording has orders on BTC, ETH or SOL"
    );
    orders
}

#[gpui_kit::test]
async fn closing_reversing_and_limit_closing_send_the_web_plans(cx: &mut TestAppContext) {
    let h = open_on(cx, "close", Network::Testnet);
    let fixture = h.connect_with_positions(cx, known_orders());
    let btc = btc_position(&fixture);
    assert!(
        btc.szi.starts_with('-'),
        "the fixture's BTC position is a short"
    );
    let size = btc.szi.trim_start_matches('-').to_owned();
    h.show(cx, "positions");

    h.exchange.reply(Ok(filled()));
    h.click(cx, "close-BTC");
    assert!(h.exists(cx, "close-dialog"));
    h.click(cx, "close-market");
    assert!(!h.exists(cx, "close-dialog"), "the dialog closes on send");
    let close = MarketClose {
        size: size.clone(),
        is_long: false,
        mark_px: "66900.5".into(),
        slippage_bps: 250.0,
    };
    assert_eq!(
        h.sent(),
        vec![planned(&OrderIntent::MarketClose(close.clone()))]
    );
    let toasts = h.toasts(cx);
    assert_eq!(toasts.len(), 1);
    assert!(
        toasts[0].starts_with("Position closed — BTC · 6.846 BTC · "),
        "{toasts:?}"
    );

    // A reverse fills twice the position.
    let reverse = planned(&OrderIntent::Reverse(close));
    let L1Action::Order(order) = &reverse else {
        panic!("a reverse is an order")
    };
    h.exchange
        .reply(Ok(ExchangeResponse::Order(vec![OrderStatus::Filled {
            total_sz: order.orders[0].size.as_str().into(),
            avg_px: "66901".into(),
            oid: 2,
            cloid: None,
        }])));
    h.click(cx, "close-BTC");
    h.click(cx, "close-reverse");
    assert_eq!(h.sent()[1], reverse);
    assert!(
        h.toasts(cx)
            .last()
            .unwrap()
            .starts_with("Position reversed — BTC")
    );

    h.exchange
        .reply(Ok(ExchangeResponse::Order(vec![OrderStatus::Error(
            "Order could not immediately match".into(),
        )])));
    h.click(cx, "close-BTC");
    h.fill(cx, "limit-close-price", "60000");
    h.click(cx, "limit-close-submit");
    assert_eq!(
        h.sent()[2],
        planned(&OrderIntent::LimitClose(LimitClose {
            size: truncate_decimals(&size, 3),
            is_long: false,
            price: "60000".into(),
        }))
    );
    let last = h.toasts(cx).pop().unwrap();
    assert!(last.contains("Order could not immediately match"), "{last}");
}

#[gpui_kit::test]
async fn position_tpsl_checks_the_mark_then_sends_position_tpsl(cx: &mut TestAppContext) {
    let h = open_on(cx, "tpsl", Network::Testnet);
    h.connect_with_positions(cx, known_orders());
    h.show(cx, "positions");
    h.click(cx, "tpsl-BTC");
    assert!(h.exists(cx, "tpsl-dialog"));
    h.fill(cx, "tpsl-tp-price", "");
    h.fill(cx, "tpsl-sl-price", "");
    assert_eq!(
        h.label(cx, "tpsl-blocked").as_deref(),
        Some("Enter TP or SL price")
    );
    // A short's take profit sits below the mark (100,000 in the asset context).
    h.fill(cx, "tpsl-tp-price", "150000");
    assert_eq!(
        h.label(cx, "tpsl-tp-error").as_deref(),
        Some("TP must be below mark")
    );
    h.click(cx, "tpsl-submit");
    assert!(h.sent().is_empty(), "an invalid TP is not sent");

    h.fill(cx, "tpsl-tp-price", "60000");
    h.fill(cx, "tpsl-sl-price", "120000");
    h.exchange.reply(Ok(ExchangeResponse::Order(vec![
        OrderStatus::WaitingForTrigger,
        OrderStatus::WaitingForTrigger,
    ])));
    h.click(cx, "tpsl-submit");
    assert_eq!(
        h.sent(),
        vec![planned(&OrderIntent::PositionTpSl(PositionTpSl {
            is_long: false,
            tp_price: Some("60000".into()),
            sl_price: Some("120000".into()),
        }))]
    );
    assert!(
        h.toasts(cx).is_empty(),
        "the web shows no toast for a good TP/SL"
    );
}

#[gpui_kit::test]
async fn cancel_and_cancel_all_send_one_cancel(cx: &mut TestAppContext) {
    let h = open_on(cx, "cancel", Network::Testnet);
    let orders = known_orders();
    h.connect_with_positions(cx, orders.clone());
    h.show(cx, "open-orders");
    let model = fake_model();
    let wire = |order: &FrontendOpenOrder| CancelWire {
        asset: model.market(&order.coin).unwrap().asset_id().get(),
        oid: order.oid,
    };
    let first = &orders.orders[0];
    h.exchange
        .reply(Ok(ExchangeResponse::Cancel(vec![CancelStatus::Success])));
    h.click(cx, &format!("cancel-order-{}", first.oid));
    assert_eq!(
        h.sent(),
        vec![L1Action::Cancel(CancelAction {
            cancels: vec![wire(first)],
            fast: false,
        })]
    );
    assert!(h.toasts(cx).is_empty(), "a good cancel shows no toast");

    h.exchange.reply(Ok(ExchangeResponse::Cancel(
        orders
            .orders
            .iter()
            .map(|_| {
                CancelStatus::Error("Order was never placed, already canceled, or filled.".into())
            })
            .collect(),
    )));
    h.click(cx, "cancel-all");
    assert_eq!(
        h.sent()[1],
        L1Action::Cancel(CancelAction {
            cancels: orders.orders.iter().map(wire).collect(),
            fast: false,
        })
    );
    let toasts = h.toasts(cx);
    assert!(toasts[0].contains("already canceled"), "{toasts:?}");
}

#[gpui_kit::test]
async fn twap_cancel_sends_twap_cancel_for_the_row(cx: &mut TestAppContext) {
    let h = open_on(cx, "twap-cancel", Network::Testnet);
    h.connect_with_positions(cx, known_orders());
    let twaps = known_twaps();
    h.feeds.send(UserData::TwapStates(twaps.clone()));
    h.settle(cx);
    h.show(cx, "twap");
    let (btc_id, _) = twaps.states[1];
    let (unknown_id, _) = twaps.states[0];
    assert!(
        !h.exists(cx, &format!("cancel-twap-{unknown_id}")),
        "no asset id, no cancel"
    );
    h.click(cx, &format!("cancel-twap-{btc_id}"));
    let asset = fake_model().market("BTC").unwrap().asset_id().get();
    assert_eq!(
        h.sent(),
        vec![L1Action::TwapCancel(ht_core::signing::TwapCancelAction {
            asset,
            twap_id: btc_id,
        })]
    );
    assert!(
        !h.exists(cx, &format!("cancel-twap-{btc_id}")),
        "Cancel waits while the cancel is in flight"
    );
    h.exchange.answer(Ok(ExchangeResponse::Other {
        kind: "twapCancel".into(),
        data: serde_json::json!({ "status": "success" }),
    }));
    h.settle(cx);
    assert!(h.toasts(cx).is_empty(), "a good cancel shows no toast");
    assert!(h.exists(cx, &format!("cancel-twap-{btc_id}")));

    h.exchange.reply(Ok(ExchangeResponse::Other {
        kind: "twapCancel".into(),
        data: serde_json::json!({ "status": { "error": "TWAP was never placed, already canceled, or filled." } }),
    }));
    h.click(cx, &format!("cancel-twap-{btc_id}"));
    let toasts = h.toasts(cx);
    assert_eq!(toasts.len(), 1);
    assert!(toasts[0].contains("already canceled"), "{toasts:?}");
}

#[gpui_kit::test]
async fn cancel_selected_sends_only_the_ticked_orders(cx: &mut TestAppContext) {
    let h = open_on(cx, "cancel-selected", Network::Testnet);
    let orders = known_orders();
    assert!(orders.orders.len() >= 3, "three known orders to pick from");
    h.connect_with_positions(cx, orders.clone());
    h.show(cx, "open-orders");
    let model = fake_model();
    let wire = |order: &FrontendOpenOrder| CancelWire {
        asset: model.market(&order.coin).unwrap().asset_id().get(),
        oid: order.oid,
    };
    let caption =
        |h: &Harness, cx: &mut TestAppContext| h.label(cx, "open-orders-caption").unwrap();
    let count = orders.orders.len();
    assert!(
        !h.exists(cx, "cancel-selected"),
        "nothing ticked, nothing to cancel"
    );
    let (first, third) = (&orders.orders[0], &orders.orders[2]);
    // Ticked out of table order: the cancel still lists them in table order.
    h.click(cx, &format!("select-order-{}", third.oid));
    h.click(cx, &format!("select-order-{}", first.oid));
    assert_eq!(caption(&h, cx), format!("{count} orders | 2 selected"));
    h.click(cx, "cancel-selected");
    assert_eq!(
        h.sent(),
        vec![L1Action::Cancel(CancelAction {
            cancels: vec![wire(first), wire(third)],
            fast: false,
        })]
    );
    assert!(
        !h.exists(cx, "cancel-selected"),
        "Cancel selected waits while its cancel is in flight"
    );
    assert!(
        !h.exists(cx, &format!("select-order-{}", first.oid)),
        "an order being canceled cannot be unticked"
    );
    h.exchange
        .answer(Ok(ExchangeResponse::Cancel(vec![CancelStatus::Success; 2])));
    h.settle(cx);

    // The header box ticks every order, then unticks them all.
    h.click(cx, "select-all-orders");
    assert_eq!(
        caption(&h, cx),
        format!("{count} orders | {count} selected")
    );
    h.click(cx, "select-all-orders");
    assert_eq!(caption(&h, cx), format!("{count} orders"));

    // A ticked order whose own Cancel is already going is left out of Cancel selected.
    let second = &orders.orders[1];
    h.click(cx, &format!("select-order-{}", first.oid));
    h.click(cx, &format!("select-order-{}", second.oid));
    h.click(cx, &format!("cancel-order-{}", second.oid));
    h.exchange
        .reply(Ok(ExchangeResponse::Cancel(vec![CancelStatus::Success])));
    h.click(cx, "cancel-selected");
    assert_eq!(
        h.sent().last().unwrap(),
        &L1Action::Cancel(CancelAction {
            cancels: vec![wire(first)],
            fast: false,
        })
    );
    assert_eq!(h.sent().len(), 3);
}

/// `AssetBadge`'s click, on every tab that has one, watched accounts included.
#[gpui_kit::test]
async fn a_row_asset_click_selects_its_market(cx: &mut TestAppContext) {
    let h = open(cx, "select-market");
    h.watch(cx, WATCHED);
    h.send_fixture(cx, &fixture("mainnet-disabled-main-only"));
    h.feeds.send(UserData::OpenOrders(known_orders()));
    h.feeds.send(UserData::TwapStates(known_twaps()));
    h.settle(cx);
    let selected = |h: &Harness, cx: &mut TestAppContext| {
        h.selected
            .read_with(cx, |selected, _| selected.name().to_string())
    };
    h.selected
        .update(cx, |selected, cx| selected.select("SOL", cx));
    h.show(cx, "positions");
    h.click_in(cx, ("positions", 0), "select-market-BTC");
    assert_eq!(selected(&h, cx), "BTC");
    h.show(cx, "open-orders");
    let order = &known_orders().orders[0];
    h.selected
        .update(cx, |selected, cx| selected.select("SOL", cx));
    h.click_in(
        cx,
        ("open-orders", 0),
        &format!("select-market-{}", order.coin),
    );
    assert_eq!(selected(&h, cx), order.coin);
    h.show(cx, "twap");
    h.selected
        .update(cx, |selected, cx| selected.select("SOL", cx));
    h.click_in(cx, ("twap", 1), "select-market-BTC");
    assert_eq!(selected(&h, cx), "BTC");
    assert!(
        !h.exists(cx, "select-market-xyz:XYZ100"),
        "a coin with no market here is not a link"
    );
    assert!(h.sent().is_empty(), "selecting writes nothing");
}

#[gpui_kit::test]
async fn watched_rows_offer_no_writes(cx: &mut TestAppContext) {
    let h = open_on(cx, "watched-writes", Network::Testnet);
    h.watch(cx, WATCHED);
    let fixture = fixture("mainnet-disabled-main-only");
    h.send_fixture(cx, &fixture);
    h.feeds.send(UserData::OpenOrders(known_orders()));
    h.settle(cx);
    h.show(cx, "positions");
    assert!(!h.rows(cx, "positions").is_empty());
    assert!(!h.exists(cx, "close-BTC"), "no close on a watched position");
    assert!(!h.exists(cx, "tpsl-BTC"));
    h.show(cx, "open-orders");
    assert!(!h.exists(cx, "cancel-all"));
    assert!(h.sent().is_empty());
}

#[gpui_kit::test]
async fn a_mainnet_close_waits_for_the_users_yes(cx: &mut TestAppContext) {
    let h = open_on(cx, "mainnet-close", Network::Mainnet);
    h.connect_with_positions(cx, known_orders());
    h.show(cx, "positions");
    h.click(cx, "close-BTC");
    h.click(cx, "close-market");
    assert!(
        h.exists(cx, "mainnet-confirm"),
        "the confirmation shows over the tables"
    );
    assert!(h.sent().is_empty(), "nothing signed before the yes");
    h.click(cx, "mainnet-confirm-cancel");
    assert!(!h.exists(cx, "mainnet-confirm"));
    assert!(h.sent().is_empty());
    assert!(h.toasts(cx).is_empty());
}

/// The fixture with BTC's `szi` replaced, or BTC gone when `szi` is `None`.
fn with_btc(fixture: &Fixture, szi: Option<&str>) -> Fixture {
    let mut perp = fixture.perp.clone();
    for (_, state) in &mut perp.clearinghouse_states {
        match szi {
            Some(szi) => {
                for asset in &mut state.asset_positions {
                    if asset.position.coin == "BTC" {
                        asset.position.szi = szi.into();
                    }
                }
            }
            None => state
                .asset_positions
                .retain(|asset| asset.position.coin != "BTC"),
        }
    }
    Fixture {
        user: fixture.user.clone(),
        web: fixture.web.clone(),
        perp,
        spot: fixture.spot.clone(),
    }
}

#[gpui_kit::test]
async fn a_close_or_reverse_sends_nothing_once_the_position_changed(cx: &mut TestAppContext) {
    let h = open_on(cx, "stale-close", Network::Testnet);
    let fixture = h.connect_with_positions(cx, known_orders());
    h.show(cx, "positions");

    // Opened on the 6.8458 BTC short; the position flips to a 1 BTC long before Reverse.
    h.click(cx, "close-BTC");
    h.send_fixture(cx, &with_btc(&fixture, Some("1.0")));
    h.click(cx, "close-reverse");
    assert!(
        h.sent().is_empty(),
        "a reverse of the old short is not sent"
    );
    let why = h.label(cx, "close-stale").expect("the dialog says why");
    assert!(why.contains("changed"), "{why}");
    assert!(why.contains("Long 1.0 BTC"), "{why}");
    // A second press confirms the live position: it reverses the long at the mid of the moment.
    h._markets
        .send(MarketsUpdate::Ctxs(vec![(
            "BTC".into(),
            AssetCtx {
                mid_px: Some("67000".into()),
                ..ctx("100000", "95000", "900")
            },
        )]))
        .unwrap();
    h.settle(cx);
    h.exchange.reply(Ok(filled()));
    h.click(cx, "close-reverse");
    assert_eq!(
        h.sent(),
        vec![planned(&OrderIntent::Reverse(MarketClose {
            size: "1.0".into(),
            is_long: true,
            mark_px: "67000".into(),
            slippage_bps: 250.0,
        }))]
    );

    h.finish_transitions(cx);
    assert!(!h.exists(cx, "close-dialog"), "the dialog closes on send");

    // The position is gone before Market Close: nothing goes out.
    h.click(cx, "close-BTC");
    h.send_fixture(cx, &with_btc(&fixture, None));
    h.click(cx, "close-market");
    assert_eq!(h.sent().len(), 1, "a close of a flat position is not sent");
    let why = h.label(cx, "close-stale").expect("the dialog says why");
    assert!(why.contains("no BTC position"), "{why}");
}

#[gpui_kit::test]
async fn a_limit_close_or_tpsl_sends_nothing_once_the_position_changed(cx: &mut TestAppContext) {
    let h = open_on(cx, "stale-limit", Network::Testnet);
    let fixture = h.connect_with_positions(cx, known_orders());
    h.show(cx, "positions");

    h.click(cx, "close-BTC");
    h.fill(cx, "limit-close-price", "60000");
    h.send_fixture(cx, &with_btc(&fixture, Some("2.0")));
    h.click(cx, "limit-close-submit");
    assert!(
        h.sent().is_empty(),
        "a limit close of the old short is not sent"
    );
    assert!(
        h.label(cx, "close-stale")
            .is_some_and(|why| why.contains("Long 2.0 BTC"))
    );
    h.key(cx, "escape");
    h.finish_transitions(cx);
    assert!(!h.exists(cx, "close-dialog"));

    h.send_fixture(cx, &fixture);
    h.click(cx, "tpsl-BTC");
    h.fill(cx, "tpsl-tp-price", "60000");
    h.fill(cx, "tpsl-sl-price", "120000");
    h.send_fixture(cx, &with_btc(&fixture, None));
    h.click(cx, "tpsl-submit");
    assert!(
        h.sent().is_empty(),
        "TP/SL for a closed position is not sent"
    );
    assert!(
        h.label(cx, "tpsl-stale")
            .is_some_and(|why| why.contains("no BTC position"))
    );
}

#[gpui_kit::test]
async fn a_partial_close_says_how_much_filled(cx: &mut TestAppContext) {
    let h = open_on(cx, "partial-close", Network::Testnet);
    h.connect_with_positions(cx, known_orders());
    h.show(cx, "positions");
    let partial = |filled: &str| {
        ExchangeResponse::Order(vec![OrderStatus::Filled {
            total_sz: filled.into(),
            avg_px: "66901".into(),
            oid: 1,
            cloid: None,
        }])
    };

    h.exchange.reply(Ok(partial("2.5")));
    h.click(cx, "close-BTC");
    h.click(cx, "close-market");
    let toast = h.toasts(cx).pop().unwrap();
    assert!(!toast.contains("Position closed"), "{toast}");
    assert!(
        toast.starts_with("Position partially closed — BTC"),
        "{toast}"
    );
    assert!(toast.contains("2.5 of 6.845,"), "{toast}");
    assert!(toast.contains("4.345 not filled"), "{toast}");
    let success = h
        .trading
        .read_with(cx, |t, cx| t.toasts(cx).last().unwrap().clone());
    assert!(
        matches!(
            success.body,
            crate::trade::ToastBody::Message { success: false, .. }
        ),
        "a partial close stays until dismissed"
    );

    h.exchange.reply(Ok(partial("3")));
    h.click(cx, "close-BTC");
    h.click(cx, "close-reverse");
    let toast = h.toasts(cx).pop().unwrap();
    assert!(!toast.contains("Position reversed"), "{toast}");
    assert!(
        toast.starts_with("Reverse partially filled — BTC"),
        "{toast}"
    );
    assert!(toast.contains("3 of 13.69"), "{toast}");
}

/// The desktop cannot approve a builder (only the main wallet can), so an account that has not
/// approved the app's fee closes without one instead of being refused.
#[gpui_kit::test]
async fn a_close_goes_without_the_builder_the_account_never_approved(cx: &mut TestAppContext) {
    for (name, max_builder_fee) in [("builder-none", Some(0)), ("builder-unknown", None)] {
        let h = open_with_builder(cx, name, Network::Testnet, max_builder_fee);
        let fixture = h.connect_with_positions(cx, known_orders());
        h.show(cx, "positions");
        h.exchange.reply(Ok(filled()));
        h.click(cx, "close-BTC");
        h.click(cx, "close-market");
        let close = OrderIntent::MarketClose(MarketClose {
            size: btc_position(&fixture)
                .szi
                .trim_start_matches('-')
                .to_owned(),
            is_long: false,
            mark_px: "66900.5".into(),
            slippage_bps: 250.0,
        });
        let model = fake_model();
        let unbuilt = build_plan(model.market("BTC").unwrap(), &close)
            .unwrap()
            .into_action(&PlanId::from_bytes(PLAN), None);
        assert_eq!(h.sent(), vec![unbuilt], "{name}");
    }
}

/// The first mainnet write waits for the "real funds" yes. A reverse built before the yes is sent
/// only if the position is still the one it was built for.
#[gpui_kit::test]
async fn a_mainnet_reverse_waiting_for_its_yes_rechecks_the_position(cx: &mut TestAppContext) {
    let h = open_on(cx, "mainnet-stale", Network::Mainnet);
    let fixture = h.connect_with_positions(cx, known_orders());
    h.show(cx, "positions");
    h.click(cx, "close-BTC");
    h.click(cx, "close-reverse");
    assert!(h.exists(cx, "mainnet-confirm"));
    h.send_fixture(cx, &with_btc(&fixture, None));
    h.click(cx, "mainnet-confirm-send");
    assert!(
        h.sent().is_empty(),
        "a reverse of a flat position is not sent"
    );
    let toast = h.toasts(cx).pop().expect("a toast says why");
    assert!(toast.contains("BTC position changed"), "{toast}");

    // Unchanged, the next one goes out.
    h.send_fixture(cx, &fixture);
    h.exchange.reply(Ok(filled()));
    h.click(cx, "close-BTC");
    h.click(cx, "close-market");
    assert_eq!(h.sent().len(), 1, "asked once per session: sent at once");
}
