//! The account panels, headless, on fake account streams built from the web's account fixtures
//! and recorded mainnet frames. Expected rows come from `ht_core` directly, column by column.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::component::dock::{DockLayout, DockSkin, panel_handle};
use gpui_kit::test::{TestAppContextExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, SharedString, TestAppContext, Window, px, size,
};
use ht_core::account::{
    AccountState, AccountStreams, BalanceKind, Balances, Venue, build_account_state,
    build_tp_sl_orders_by_coin, get_balance_decimals, get_balances, get_order_value,
    parse_account_mode,
};
use ht_core::display::{
    Locale, NumInput, NumberOpts, PriceOpts, SignDisplay, TokenOpts, format_percent, format_price,
    format_token, format_usd,
};
use ht_core::signing::{Address, PrivateKey};
use ht_core::wire_account::{
    AllDexsClearinghouseState, FrontendOpenOrder, SpotClearinghouseState, WebData3UserState,
};
use ht_hl::Network;
use ht_hl::agents::AgentGrant;
use ht_hl::ws::UserStream;
use ht_hl::ws::types::{ServerFrame, WsData, parse_frame};
use ht_hl::ws::user::{OpenOrders, SpotState, UserData, WebData3};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

// Not `super::*`: its `gpui_kit::*` would make `#[test]` inside `#[gpui_kit::test]` recurse.
use super::format::{date_time, liquidation_price, local_offset};
use super::{summary, tabs};
use crate::account::keystore::MemoryStore;
use crate::account::{Account, AgentCheck, CheckResult, Credentials};
use crate::markets::tests::{ctx, fake_model};
use crate::markets::{AssetCtx, Markets, MarketsUpdate};
use crate::store::{SelectedMarket, Store};
use crate::theme;
use crate::user::feeds::UserFeeds;
use crate::user::feeds::fake::FakeUserFeeds;
use crate::user::{AccountData, Viewing};

const WAIT: Duration = Duration::from_secs(2);
const L: Locale = Locale::EnUs;
// Hardhat's dev accounts #0 and #1: keys the whole internet knows. Test use only.
const AGENT_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const ACCOUNT: &str = "0x00000000000000000000000000000000000000aa";
const WATCHED: &str = "0x010461c14e146ac35fe42271bdc1134ee31c703a";

struct Approves;

impl AgentCheck for Approves {
    fn check(&self, _: Address, _: Address) -> oneshot::Receiver<CheckResult> {
        let (tx, rx) = oneshot::channel();
        tx.send(Ok(Some(AgentGrant {
            name: Some("HT Desktop".into()),
            valid_until: None,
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
    _markets: mpsc::UnboundedSender<MarketsUpdate>,
}

fn open(cx: &mut TestAppContext, name: &str) -> Harness {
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
    let account = cx.new(|cx| {
        Account::new(
            Network::Mainnet,
            store.clone(),
            Arc::<MemoryStore>::default(),
            Arc::new(Approves),
            Arc::new(crate::trade::fake::FakeExchange::default()),
            cx,
        )
    });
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
        let tabs = tabs(&data, &markets, window, cx);
        let summary = panel_handle(summary(&data, &markets, &selected, cx));
        let layout = DockLayout::h_split()
            .child(tabs, None)
            .child(DockLayout::tabs().panel_view(summary, cx), Some(px(320.)));
        area.update(cx, |area, cx| area.set_center(layout, window, cx));
        Root::new(area, window, cx)
    });
    Harness {
        window: window.into(),
        feeds,
        data,
        account,
        store,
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
                _ => "Add".into(),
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
    assert!(shown.len() >= 3);
    h.show(cx, "funding-history");
    assert_eq!(
        h.label(cx, "funding-history-message").as_deref(),
        Some("Loading funding history...")
    );
}
