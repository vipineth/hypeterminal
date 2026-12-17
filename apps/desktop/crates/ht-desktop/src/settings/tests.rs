//! Settings on the real workspace and shell, headless, over fake networks: no sockets, no Keychain.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::component::Theme as KitTheme;
use gpui_kit::test::{TestAppContextExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, TestAppContext, Window, px, size};
use ht_core::signing::{Address, CancelAction, CancelWire, L1Action, PrivateKey};
use ht_hl::Network;
use ht_hl::agents::AgentGrant;
use ht_hl::exchange::{CancelStatus, ExchangeResponse};
use ht_hl::ws::ConnectionState;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::sync::{oneshot, watch};

use super::session::{Backend, Parts};
use super::{OpenSettings, Preferences, Workspace};
use crate::account::keystore::{MemoryStore, SecretStore};
use crate::account::{AgentCheck, Approval, CheckResult, short_address};
use crate::chart::{CandleSource, CandleStream, CandleUpdate};
use crate::markets::MarketsUpdate;
use crate::markets::tests::{ctx, fake_model};
use crate::store::{SavedAccount, Settings, Store, Theme};
use crate::trade::fake::FakeExchange;
use crate::trade::{Reading, Submission, TradingGlobal};
use crate::{shell, theme};
use ht_core::order_plan::DEFAULT_BUILDER_FEE;

const WAIT: Duration = Duration::from_secs(2);
// Hardhat's dev key #0: the whole internet knows it. Test use only.
const AGENT_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const ACCOUNT: &str = "0x00000000000000000000000000000000000000aa";

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("ht-desktop-settings-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    dir
}

#[test]
fn defaults_match_the_web() {
    let settings = Settings::default();
    assert_eq!(settings.slippage_percent(), 2.5);
    assert_eq!(settings.slippage_bps(), 250.);
    assert!(!settings.orderbook_in_quote());
    assert_eq!(settings.theme(), Theme::Dark);
    assert_eq!(settings.network(), Network::Mainnet);
}

#[test]
fn a_settings_file_from_before_these_fields_still_loads() {
    let dir = temp_dir("old-file");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"selectedMarket":"ETH","network":"testnet","account":{"address":"0xaa","network":"testnet"}}"#,
    )
    .unwrap();
    let settings = Store::in_dir(&dir).load();
    assert_eq!(settings.selected_market.as_deref(), Some("ETH"));
    assert_eq!(settings.network(), Network::Testnet);
    assert_eq!(settings.account.as_ref().unwrap().address, "0xaa");
    assert_eq!(settings.slippage_percent(), 2.5);
    assert!(!settings.orderbook_in_quote());
    assert_eq!(settings.theme(), Theme::Dark);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_file_uses_the_web_names_and_slippage_reads_clamped() {
    let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap();
    let saved =
        read(r#"{"marketOrderSlippagePercent":1.2,"showOrderbookInQuote":true,"theme":"light"}"#);
    assert_eq!(saved.slippage_bps(), 120.);
    assert!(saved.orderbook_in_quote());
    assert_eq!(saved.theme(), Theme::Light);
    assert_eq!(
        read(r#"{"marketOrderSlippagePercent":9}"#).slippage_percent(),
        5.
    );
    assert_eq!(
        read(r#"{"marketOrderSlippagePercent":0}"#).slippage_percent(),
        0.1
    );
}

#[gpui_kit::test]
fn a_write_keeps_fields_saved_by_others_since(cx: &mut TestAppContext) {
    let dir = temp_dir("merge");
    let store = Store::in_dir(&dir);
    let preferences = cx.new(|_| Preferences::new(store.clone()));
    // Another part of the app saves after the preferences loaded.
    store.save(&Settings {
        selected_market: Some("SOL".into()),
        ..store.load()
    });
    preferences.update(cx, |preferences, cx| {
        preferences.set_slippage_percent(1.234, cx)
    });
    let saved = store.load();
    assert_eq!(saved.selected_market.as_deref(), Some("SOL"));
    assert_eq!(
        saved.market_order_slippage_percent,
        Some(1.23),
        "two decimals, as the web's input allows"
    );
    std::fs::remove_dir_all(dir).ok();
}

#[gpui_kit::test]
fn the_theme_survives_a_relaunch(first: &mut TestAppContext, second: &mut TestAppContext) {
    let dir = temp_dir("theme-relaunch");
    let launch = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            let preferences = cx.new(|_| Preferences::new(Store::in_dir(&dir)));
            Preferences::install(preferences.clone(), cx);
            preferences
        })
    };
    let dark = |cx: &mut TestAppContext| cx.update(|cx| KitTheme::global(cx).mode.is_dark());

    let preferences = launch(first);
    assert!(dark(first), "dark by default");
    preferences.update(first, |preferences, cx| {
        preferences.set_theme(Theme::Light, cx)
    });
    assert!(!dark(first), "switching shows at once");

    launch(second);
    assert!(!dark(second), "the next launch starts light");
    std::fs::remove_dir_all(dir).ok();
}

/// One network the fake backend started.
struct Started {
    network: Network,
    markets: UnboundedSender<MarketsUpdate>,
    connection: watch::Sender<ConnectionState>,
    /// The accounts this network's check was asked about.
    checks: Arc<Mutex<Vec<Address>>>,
    /// Where this network's account sends its writes.
    exchange: Arc<FakeExchange>,
}

#[derive(Default)]
struct FakeBackend {
    started: RefCell<Vec<Started>>,
    /// Every candle stream the chart opened: on which network, for which coin, and its feed.
    candles: Rc<RefCell<Vec<OpenedCandles>>>,
}

type OpenedCandles = (Network, String, UnboundedSender<CandleUpdate>);

impl FakeBackend {
    fn networks(&self) -> Vec<Network> {
        self.started.borrow().iter().map(|s| s.network).collect()
    }
}

/// Approves every agent, and remembers who asked.
struct FakeCheck(Arc<Mutex<Vec<Address>>>);

impl AgentCheck for FakeCheck {
    fn check(&self, account: Address, _: Address) -> oneshot::Receiver<CheckResult> {
        self.0.lock().unwrap().push(account);
        let (tx, rx) = oneshot::channel();
        tx.send(Ok(Some(Approval {
            grant: AgentGrant {
                name: Some("HT Desktop".into()),
                valid_until: None,
            },
            max_builder_fee: Some(DEFAULT_BUILDER_FEE),
        })))
        .ok();
        rx
    }
}

/// BTC marks 100,000 on mainnet and 45,000 on testnet, so the header shows which one answered.
fn btc_mark(network: Network) -> &'static str {
    match network {
        Network::Mainnet => "100000",
        Network::Testnet => "45000",
    }
}

impl Backend for FakeBackend {
    fn start(&self, network: Network, cx: &mut App) -> Parts {
        let candles = self.candles.clone();
        cx.set_global(CandleSource::new(move |coin, _| {
            let (tx, updates) = mpsc::unbounded_channel();
            let (older, _) = mpsc::unbounded_channel();
            candles.borrow_mut().push((network, coin.to_owned(), tx));
            CandleStream { updates, older }
        }));
        let (markets, rx) = mpsc::unbounded_channel();
        markets.send(MarketsUpdate::Model(fake_model())).unwrap();
        markets
            .send(MarketsUpdate::Ctxs(vec![(
                "BTC".into(),
                ctx(btc_mark(network), btc_mark(network), "900"),
            )]))
            .unwrap();
        let (connection, state) = watch::channel(ConnectionState::Open);
        let checks = Arc::new(Mutex::new(Vec::new()));
        let exchange = Arc::new(FakeExchange::default());
        self.started.borrow_mut().push(Started {
            network,
            markets,
            connection,
            checks: checks.clone(),
            exchange: exchange.clone(),
        });
        Parts {
            markets: rx,
            connection: state,
            check: Arc::new(FakeCheck(checks)),
            exchange,
        }
    }
}

struct Harness {
    window: AnyWindowHandle,
    backend: Rc<FakeBackend>,
    preferences: Entity<Preferences>,
    store: Store,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

/// The app as `main` builds it, over the fake backend, with an approved testnet agent saved.
fn open(cx: &mut TestAppContext, name: &str) -> Harness {
    let dir = temp_dir(name);
    let store = Store::in_dir(&dir);
    let account = Address::parse(ACCOUNT).unwrap();
    store.save(&Settings {
        account: Some(SavedAccount {
            address: account.to_string(),
            network: "testnet".into(),
        }),
        favorites: Some(vec!["BTC".into(), "ETH".into()]),
        ..Settings::default()
    });
    let keys = Arc::new(MemoryStore::default());
    keys.save(&format!("testnet:{account}"), AGENT_KEY).unwrap();
    let backend = Rc::new(FakeBackend::default());
    let preferences = cx.update(|cx| {
        gpui_kit::init(cx);
        theme::init(cx);
        shell::bind_keys(cx);
        super::init(cx);
        let preferences = cx.new(|_| Preferences::new(store.clone()));
        Preferences::install(preferences.clone(), cx);
        preferences
    });
    let window = cx.open_window(size(px(1280.), px(800.)), {
        let (backend, store, preferences) = (backend.clone(), store.clone(), preferences.clone());
        move |window, cx| {
            let workspace = cx.new(|cx| {
                Workspace::new(
                    backend,
                    store,
                    keys as Arc<dyn SecretStore>,
                    &preferences,
                    window,
                    cx,
                )
            });
            Root::new(workspace, window, cx)
        }
    });
    cx.run_until_parked();
    Harness {
        window: window.into(),
        backend,
        preferences,
        store,
        dir,
    }
}

fn label(window: &Window, id: impl Into<gpui_kit::ElementId>) -> String {
    window.find(id).label().unwrap_or_default().to_owned()
}

/// The favourites strip's chips, by market label.
fn favorite_chips(window: &Window) -> Vec<String> {
    (0..4usize)
        .filter_map(|index| window.try_find(("favorite-chip", index)))
        .map(|chip| chip.label().unwrap_or_default().to_owned())
        .collect()
}

/// The app's trading entity and the network of the account it signs for.
fn trading(cx: &mut TestAppContext) -> (gpui_kit::EntityId, Network) {
    cx.update(|cx| {
        let trading = cx.global::<TradingGlobal>().0.clone();
        let network = trading.read(cx).account().read(cx).network();
        (trading.entity_id(), network)
    })
}

fn dialogs(window: &Window) -> usize {
    window.find_all("settings-dialog").len()
}

impl Harness {
    fn on<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx)
        })
        .unwrap()
    }

    async fn open_settings(&self, cx: &mut TestAppContext) {
        self.on(cx, |window, cx| window.press("cmd-,", cx));
        cx.wait_for(self.window, WAIT, |window, _| dialogs(window) == 1)
            .await;
    }
}

#[gpui_kit::test]
async fn cmd_comma_opens_one_settings_dialog(cx: &mut TestAppContext) {
    let h = open(cx, "shortcut");
    h.open_settings(cx).await;
    h.on(cx, |window, cx| window.press("cmd-,", cx));
    cx.run_until_parked();
    h.on(cx, |window, _| {
        assert_eq!(dialogs(window), 1, "not stacked")
    });
}

#[gpui_kit::test]
async fn the_menu_item_and_the_gear_open_settings(cx: &mut TestAppContext) {
    let h = open(cx, "menu");
    // The app menu dispatches the action to the window, as here.
    cx.dispatch_action(h.window, OpenSettings);
    cx.wait_for(h.window, WAIT, |window, _| dialogs(window) == 1)
        .await;
    h.on(cx, |window, cx| window.press("escape", cx));
    cx.wait_for(h.window, WAIT, |window, _| dialogs(window) == 0)
        .await;
    h.on(cx, |window, cx| window.click("settings-button", cx));
    cx.wait_for(h.window, WAIT, |window, _| dialogs(window) == 1)
        .await;
}

#[gpui_kit::test]
async fn the_quote_switch_and_the_book_share_one_setting(cx: &mut TestAppContext) {
    let h = open(cx, "quote");
    h.on(cx, |window, _| {
        assert_eq!(label(window, "book-size-unit"), "Size (BTC)")
    });
    h.open_settings(cx).await;
    h.on(cx, |window, cx| {
        assert_eq!(window.find("settings-book-quote").checked(), Some(false));
        window.click("settings-book-quote", cx);
    });
    cx.run_until_parked();
    assert_eq!(h.store.load().show_orderbook_in_quote, Some(true));
    h.on(cx, |window, cx| {
        assert_eq!(window.find("settings-book-quote").checked(), Some(true));
        assert_eq!(label(window, "book-size-unit"), "Size (USDC)");
        window.press("escape", cx);
    });
    cx.wait_for(h.window, WAIT, |window, _| dialogs(window) == 0)
        .await;
    // The book's own toggle writes the same setting.
    h.on(cx, |window, cx| window.click("book-size-unit", cx));
    cx.run_until_parked();
    assert_eq!(h.store.load().show_orderbook_in_quote, Some(false));
    h.on(cx, |window, _| {
        assert_eq!(label(window, "book-size-unit"), "Size (BTC)")
    });
}

#[gpui_kit::test]
async fn the_theme_controls_switch_and_save_the_theme(cx: &mut TestAppContext) {
    let h = open(cx, "theme");
    let dark = |cx: &mut TestAppContext| cx.update(|cx| KitTheme::global(cx).mode.is_dark());
    h.on(cx, |window, cx| {
        assert_eq!(label(window, "theme-toggle"), "Switch to light mode");
        window.click("theme-toggle", cx);
    });
    cx.run_until_parked();
    assert!(!dark(cx));
    assert_eq!(h.store.load().theme, Some(Theme::Light));
    h.on(cx, |window, _| {
        assert_eq!(label(window, "theme-toggle"), "Switch to dark mode")
    });

    h.open_settings(cx).await;
    h.on(cx, |window, cx| {
        assert_eq!(window.find("settings-theme-light").selected(), Some(true));
        window.click("settings-theme-dark", cx);
    });
    cx.run_until_parked();
    assert!(dark(cx));
    assert_eq!(h.store.load().theme, Some(Theme::Dark));
    h.on(cx, |window, _| {
        assert_eq!(window.find("settings-theme-dark").selected(), Some(true))
    });
}

#[gpui_kit::test]
async fn typing_a_slippage_saves_it_within_the_web_range(cx: &mut TestAppContext) {
    let h = open(cx, "slippage");
    h.open_settings(cx).await;
    let slippage = |h: &Harness, cx: &mut TestAppContext| {
        h.preferences
            .read_with(cx, |preferences, _| preferences.settings().slippage_bps())
    };
    let field = |h: &Harness, cx: &mut TestAppContext| {
        h.on(cx, |window, _| {
            window
                .find("settings-slippage")
                .value()
                .unwrap_or_default()
                .to_owned()
        })
    };
    assert_eq!(field(&h, cx), "2.5");
    h.on(cx, |window, cx| {
        window.click("settings-slippage", cx);
        window.press("cmd-a", cx);
        window.input("1.2", cx);
    });
    cx.run_until_parked();
    assert_eq!(slippage(&h, cx), 120.);
    assert_eq!(h.store.load().market_order_slippage_percent, Some(1.2));

    h.on(cx, |window, cx| {
        window.press("cmd-a", cx);
        window.input("9", cx);
    });
    cx.run_until_parked();
    assert_eq!(slippage(&h, cx), 500., "clamped to 5%");
    assert_eq!(
        field(&h, cx),
        "9",
        "what is typed stays while it means the saved value"
    );
    h.on(cx, |window, cx| {
        assert!(window.try_find("settings-effective-slippage").is_some());
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(
        field(&h, cx),
        "5",
        "committing displays the effective value"
    );
    h.on(cx, |window, _| {
        assert!(window.try_find("settings-effective-slippage").is_none())
    });

    // A click a quarter of the way along the slider writes the same setting, and the field
    // follows it.
    h.on(cx, |window, cx| {
        let width = window.find("settings-slippage-slider").bounds().size.width;
        window.click_at(
            "settings-slippage-slider",
            gpui_kit::point(width / 4., px(8.)),
            cx,
        );
    });
    cx.run_until_parked();
    let saved = h.store.load().market_order_slippage_percent.unwrap();
    assert!(
        (1.0..=1.6).contains(&saved),
        "about a quarter of 0.1..5: {saved}"
    );
    assert_eq!(
        saved,
        (saved * 100.).round() / 100.,
        "two decimals: {saved}"
    );
    assert_eq!(field(&h, cx), format!("{saved}"));
}

#[gpui_kit::test]
async fn switching_network_rebuilds_on_the_new_network(cx: &mut TestAppContext) {
    let h = open(cx, "network");
    cx.simulate_window_resize(h.window, size(px(1680.), px(900.)));
    let account = short_address(&Address::parse(ACCOUNT).unwrap());
    h.on(cx, |window, _| {
        assert_eq!(label(window, "market-price"), "$100,000");
        assert_eq!(
            label(window, "account-button"),
            "Connect Wallet",
            "the saved agent is testnet's"
        );
        assert!(window.try_find("testnet-banner").is_none());
        assert_eq!(favorite_chips(window), ["BTC-USDC", "ETH-USDC"]);
        assert_eq!(label(window, ("favorite-price", 0usize)), "$100,000");
    });
    let (mainnet_trading, trading_network) = trading(cx);
    assert_eq!(trading_network, Network::Mainnet);
    assert_eq!(h.backend.networks(), [Network::Mainnet]);
    assert!(
        h.backend.started.borrow()[0]
            .checks
            .lock()
            .unwrap()
            .is_empty()
    );

    h.open_settings(cx).await;
    h.on(cx, |window, cx| {
        assert_eq!(
            window.find("settings-network-mainnet").selected(),
            Some(true)
        );
        window.click("settings-network-testnet", cx);
    });
    cx.run_until_parked();

    assert_eq!(h.backend.networks(), [Network::Mainnet, Network::Testnet]);
    {
        let started = h.backend.started.borrow();
        let (mainnet, testnet) = (&started[0], &started[1]);
        assert!(
            mainnet.markets.is_closed() && mainnet.connection.is_closed(),
            "mainnet's streams are dropped"
        );
        assert_eq!(
            *testnet.checks.lock().unwrap(),
            [Address::parse(ACCOUNT).unwrap()],
            "testnet's client checks testnet's saved agent"
        );
        assert!(mainnet.checks.lock().unwrap().is_empty());
    }
    assert_eq!(h.store.load().network(), Network::Testnet);
    {
        let candles = h.backend.candles.borrow();
        let (network, coin, _) = candles.last().unwrap();
        assert_eq!(
            (*network, coin.as_str()),
            (Network::Testnet, "BTC"),
            "the chart reopens on testnet"
        );
        assert!(
            candles
                .iter()
                .filter(|(network, ..)| *network == Network::Mainnet)
                .all(|(.., feed)| feed.is_closed()),
            "mainnet's candle streams are dropped"
        );
    }
    let (testnet_trading, trading_network) = trading(cx);
    assert_eq!(
        trading_network,
        Network::Testnet,
        "trading signs for the new account"
    );
    assert_ne!(
        testnet_trading, mainnet_trading,
        "a new session starts with no mainnet confirmation"
    );
    h.on(cx, |window, cx| {
        assert_eq!(dialogs(window), 0, "the dialog closes, as the web reloads");
        assert_eq!(
            label(window, "market-price"),
            "$45,000",
            "markets come from testnet"
        );
        assert_eq!(label(window, "testnet-banner"), "You are on Testnet");
        assert_eq!(label(window, "account-button"), account);
        assert_eq!(
            favorite_chips(window),
            ["BTC-USDC", "ETH-USDC"],
            "the favourites strip survives the switch"
        );
        assert_eq!(label(window, ("favorite-price", 0usize)), "$45,000");
        // The new shell has the keyboard.
        window.press("cmd-k", cx);
    });
    cx.wait_for(h.window, WAIT, |window, _| {
        window.try_find("market-search").is_some()
    })
    .await;
    h.on(cx, |window, cx| window.press("escape", cx));
    cx.run_until_parked();

    // Back on mainnet the testnet account is not shown, and stays saved for testnet.
    h.preferences.update(cx, |preferences, cx| {
        preferences.set_network(Network::Mainnet, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        h.backend.networks(),
        [Network::Mainnet, Network::Testnet, Network::Mainnet]
    );
    assert!(h.backend.started.borrow()[1].markets.is_closed());
    h.on(cx, |window, _| {
        assert_eq!(label(window, "market-price"), "$100,000");
        assert_eq!(label(window, "account-button"), "Connect Wallet");
        assert!(window.try_find("testnet-banner").is_none());
    });
    assert_eq!(h.store.load().account.unwrap().network, "testnet");
}

/// Read-only: testnet's meta parses and its markets load, as the network switch needs.
#[gpui_kit::test]
#[ignore]
async fn live_testnet_markets_load(cx: &mut TestAppContext) {
    let backend = super::HlBackend::spawn();
    let mut parts = cx.update(|cx| backend.start(Network::Testnet, cx));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        match parts.markets.try_recv() {
            Ok(MarketsUpdate::Model(model)) => {
                assert!(model.market("BTC").is_some(), "testnet lists BTC");
                break;
            }
            Ok(MarketsUpdate::Failed(error)) => panic!("testnet markets failed: {error}"),
            Ok(MarketsUpdate::Ctxs(_)) | Err(mpsc::error::TryRecvError::Empty) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "no testnet markets in 30 s"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => panic!("{error}"),
        }
    }
}

/// After a switch the order ticket's path (the session's `Trading`, the account's signer, its
/// exchange client) signs with testnet's saved agent and posts to testnet's exchange only.
#[gpui_kit::test]
async fn after_a_switch_writes_go_to_the_testnet_exchange(cx: &mut TestAppContext) {
    let h = open(cx, "testnet-writes");
    h.preferences.update(cx, |preferences, cx| {
        preferences.set_network(Network::Testnet, cx)
    });
    cx.run_until_parked();
    h.on(cx, |window, _| {
        assert_eq!(
            label(window, "account-button"),
            short_address(&Address::parse(ACCOUNT).unwrap()),
            "testnet's saved account is shown"
        )
    });
    let trading = cx.update(|cx| cx.global::<TradingGlobal>().0.clone());
    let testnet = h.backend.started.borrow()[1].exchange.clone();
    testnet.reply(Ok(ExchangeResponse::Cancel(vec![CancelStatus::Success])));
    trading.update(cx, |trading, cx| {
        trading.submit(
            Submission {
                action: L1Action::Cancel(CancelAction {
                    cancels: vec![CancelWire { asset: 0, oid: 7 }],
                    fast: false,
                }),
                reading: Reading::Cancel { oids: vec![7] },
            },
            cx,
        )
    });
    cx.run_until_parked();

    let sent = testnet.sent();
    assert_eq!(
        sent.len(),
        1,
        "one write, at once: testnet asks no confirmation"
    );
    assert_eq!(
        sent[0].signer,
        PrivateKey::from_hex(AGENT_KEY).unwrap().address()
    );
    assert!(!sent[0].mainnet, "no mainnet opt-in rides along");
    assert!(
        h.backend.started.borrow()[0].exchange.sent().is_empty(),
        "mainnet's exchange sees nothing"
    );
}
