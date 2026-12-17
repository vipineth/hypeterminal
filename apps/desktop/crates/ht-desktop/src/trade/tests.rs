//! The order ticket, headless, on a fake exchange: what it would sign, what the button says,
//! what the toasts say, and that nothing reaches mainnet without the user's yes. Expected
//! actions come from `ht_core::order_plan` directly, from intents written out here.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::Root;
use gpui_kit::component::v_flex;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, TestAppContext, Window, px, size,
};
use ht_core::market::Market;
use ht_core::order_format::{Side, TpSl};
use ht_core::order_plan::{
    AttachedTpSl, DEFAULT_BUILDER_FEE, LimitEntry, MarketEntry, OrderIntent, PLAN_ID_BYTES, PlanId,
    ScaleEntry, TriggerEntry, TwapEntry, build_plan, default_builder,
};
use ht_core::signing::{Address, L1Action, PrivateKey, Tif, UpdateLeverageAction};
use ht_core::wire_account::{ActiveAssetData, AllDexsClearinghouseState, Leverage};
use ht_hl::Network;
use ht_hl::agents::AgentGrant;
use ht_hl::exchange::{ExchangeError, ExchangeResponse, OrderStatus};
use ht_hl::ws::user::{SpotState, UserData, WebData3};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use super::fake::FakeExchange;
use super::panel::OrderEntryPanel;
use super::{TradeOverlay, Trading};
use crate::account::keystore::MemoryStore;
use crate::account::{Account, AgentCheck, Approval, CheckResult, Credentials};
use crate::book::OrderEntryDraft;
use crate::markets::tests::{ctx, fake_model};
use crate::markets::{AssetCtx, Markets, MarketsUpdate};
use crate::settings::{Preferences, PreferencesGlobal};
use crate::store::{SelectedMarket, Store};
use crate::theme;
use crate::user::AccountData;
use crate::user::feeds::UserFeeds;
use crate::user::feeds::fake::FakeUserFeeds;

// Hardhat's dev account #0: a key the whole internet knows. Test use only.
const AGENT_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
const ACCOUNT: &str = "0x00000000000000000000000000000000000000aa";
const PLAN: [u8; PLAN_ID_BYTES] = [7; PLAN_ID_BYTES];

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

/// The ticket and the overlay in one window, as the shell lays them out.
struct Host {
    panel: Entity<OrderEntryPanel>,
    overlay: Entity<TradeOverlay>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .relative()
            .child(self.panel.clone())
            .child(self.overlay.clone())
    }
}

struct Harness {
    window: AnyWindowHandle,
    panel: Entity<OrderEntryPanel>,
    exchange: Arc<FakeExchange>,
    feeds: Rc<FakeUserFeeds>,
    account: Entity<Account>,
    trading: Entity<Trading>,
    draft: Entity<OrderEntryDraft>,
    markets: Entity<Markets>,
    selected: Entity<SelectedMarket>,
    _markets: mpsc::UnboundedSender<MarketsUpdate>,
}

fn open(cx: &mut TestAppContext, name: &str, network: Network) -> Harness {
    open_with_builder(cx, name, network, Some(DEFAULT_BUILDER_FEE))
}

/// With the most the account approved the app's builder to charge, if Hyperliquid said.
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
    let dir = std::env::temp_dir().join(format!("ht-desktop-trade-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let store = Store::in_dir(&dir);
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(MarketsUpdate::Model(fake_model())).unwrap();
    tx.send(MarketsUpdate::Ctxs(vec![
        (
            "BTC".into(),
            AssetCtx {
                mid_px: Some("100000".into()),
                ..ctx("100000", "95000", "900")
            },
        ),
        (
            "PURR/USDC".into(),
            AssetCtx {
                mid_px: Some("0.2".into()),
                ..ctx("0.2", "0.2", "900")
            },
        ),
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
    let feeds = Rc::new(FakeUserFeeds::default());
    let data = cx.new(|cx| {
        AccountData::new(
            Some(account.clone()),
            Some(feeds.clone() as Rc<dyn UserFeeds>),
            cx,
        )
    });
    let trading = cx.new(|_| Trading::new(account.clone(), Arc::new(|| PlanId::from_bytes(PLAN))));
    let draft = cx.new(|_| OrderEntryDraft::default());
    cx.run_until_parked();
    let made = Rc::new(std::cell::RefCell::new(None));
    let window = {
        let made = made.clone();
        let (markets, selected, data, trading, draft, feeds) = (
            markets.clone(),
            selected.clone(),
            data.clone(),
            trading.clone(),
            draft.clone(),
            feeds.clone(),
        );
        cx.open_window(size(px(400.), px(1100.)), move |window, cx| {
            let panel = cx.new(|cx| {
                OrderEntryPanel::new(
                    markets,
                    selected,
                    data,
                    trading.clone(),
                    draft,
                    Some(feeds as Rc<dyn UserFeeds>),
                    window,
                    cx,
                )
            });
            made.replace(Some(panel.clone()));
            let overlay = cx.new(|cx| TradeOverlay::new(trading, cx));
            let host = cx.new(|_| Host { panel, overlay });
            Root::new(host, window, cx)
        })
    };
    let panel = made.borrow_mut().take().unwrap();
    Harness {
        window: window.into(),
        panel,
        exchange,
        feeds,
        account,
        trading,
        draft,
        markets,
        selected,
        _markets: tx,
    }
}

fn repo() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

impl Harness {
    fn settle(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(crate::markets::FRAME);
        cx.run_until_parked();
    }

    /// Connects the API wallet and sends an account with $97 and no positions (the web's
    /// `p3-default` fixture, moved to this address), then BTC's `activeAssetData`.
    fn connect(&self, cx: &mut TestAppContext) {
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
        let path =
            repo().join("apps/terminal/src/domain/trade/__fixtures__/account/p3-default.json");
        let mut json: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        json["webData3UserState"]["user"] = ACCOUNT.into();
        self.feeds.send(UserData::WebData3(WebData3 {
            user_state: serde_json::from_value(json["webData3UserState"].clone()).unwrap(),
        }));
        self.feeds.send(UserData::AllDexsClearinghouseState(
            AllDexsClearinghouseState {
                user: ACCOUNT.into(),
                clearinghouse_states: serde_json::from_value(json["clearinghouseStates"].clone())
                    .unwrap(),
            },
        ));
        self.feeds.send(UserData::SpotState(SpotState {
            user: ACCOUNT.into(),
            spot_state: serde_json::from_value(json["spot"].clone()).unwrap(),
        }));
        self.settle(cx);
        self.quote(cx, "15000", "1.5");
    }

    fn quote(&self, cx: &mut TestAppContext, available: &str, max: &str) {
        self.feeds.send_quote(ActiveAssetData {
            user: ACCOUNT.into(),
            coin: "BTC".into(),
            leverage: Leverage::Cross { value: 10 },
            max_trade_szs: [max.into(), max.into()],
            available_to_trade: [available.into(), available.into()],
            mark_px: "100000".into(),
        });
        self.settle(cx);
    }

    fn choose_order_type(&self, cx: &mut TestAppContext, id: &str) {
        self.click(cx, "order-type");
        self.click(cx, id);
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

    /// Replaces a field's text by typing, as a user would.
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

    fn label(&self, cx: &mut TestAppContext, id: &str) -> Option<String> {
        let id = SharedString::from(id.to_owned());
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(id)
                .and_then(|element| element.label().map(str::to_owned))
        })
        .unwrap()
    }

    fn exists(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = SharedString::from(id.to_owned());
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn input_text(&self, cx: &mut TestAppContext, id: &str) -> String {
        self.panel
            .read_with(cx, |panel, cx| panel.field_text(id, cx))
    }

    fn button(&self, cx: &mut TestAppContext) -> (String, bool) {
        let disabled = cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.find("order-submit").disabled()
            })
            .unwrap();
        (
            self.label(cx, "order-submit").unwrap(),
            disabled.unwrap_or(false),
        )
    }

    fn toasts(&self, cx: &mut TestAppContext) -> Vec<String> {
        let count = self.trading.read_with(cx, |t, cx| t.toasts(cx));
        count
            .iter()
            .filter_map(|toast| self.label(cx, &format!("order-toast-{}", toast.id)))
            .collect()
    }

    fn market(&self, cx: &mut TestAppContext, name: &str) -> Market {
        self.markets
            .read_with(cx, |markets, _| markets.market(name).cloned())
            .unwrap()
    }

    fn select(&self, cx: &mut TestAppContext, name: &str) {
        self.selected
            .update(cx, |selected, cx| selected.select(name, cx));
        cx.run_until_parked();
    }

    fn sent_actions(&self) -> Vec<L1Action> {
        self.exchange
            .sent()
            .into_iter()
            .map(|sent| sent.action)
            .collect()
    }
}

/// Clicks and typing that fill the ticket for one case.
type Fill = dyn Fn(&Harness, &mut TestAppContext);

fn expected(market: &Market, intent: &OrderIntent) -> L1Action {
    build_plan(market, intent)
        .unwrap()
        .into_action(&PlanId::from_bytes(PLAN), Some(default_builder()))
}

fn resting(oid: u64) -> ExchangeResponse {
    ExchangeResponse::Order(vec![OrderStatus::Resting { oid, cloid: None }])
}

/// One ticket submission per case, each read against the plan `ht_core` builds for the intent
/// the web would send.
#[gpui_kit::test]
async fn the_ticket_sends_exactly_the_plan_the_web_would(cx: &mut TestAppContext) {
    let h = open(cx, "grid", Network::Testnet);
    h.connect(cx);
    let btc = h.market(cx, "BTC");
    let none = || None::<AttachedTpSl>;

    let mut cases: Vec<(&str, Box<Fill>, OrderIntent)> = vec![
        (
            "market buy in base",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-market");
                h.fill(cx, "order-size", "0.02");
            }),
            OrderIntent::Market(MarketEntry {
                side: Side::Buy,
                size: "0.02".into(),
                mark_px: "100000".into(),
                slippage_bps: 250.0,
                reduce_only: false,
                tp_sl: none(),
            }),
        ),
        (
            "market sell, reduce only, sized in USD",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-market");
                h.click(cx, "side-sell");
                h.click(cx, "order-size-unit");
                h.fill(cx, "order-size", "2500");
                h.click(cx, "order-reduce-only");
            }),
            OrderIntent::Market(MarketEntry {
                side: Side::Sell,
                size: "0.025".into(),
                mark_px: "100000".into(),
                slippage_bps: 250.0,
                reduce_only: true,
                tp_sl: none(),
            }),
        ),
        (
            "limit buy ALO",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-limit");
                h.fill(cx, "order-limit-price", "50000");
                // Side and size unit stay from the last order, as on the web.
                h.click(cx, "side-buy");
                h.click(cx, "order-size-unit");
                h.fill(cx, "order-size", "0.001");
                h.click(cx, "order-tif");
                h.click(cx, "order-tif-alo");
            }),
            OrderIntent::Limit(LimitEntry {
                side: Side::Buy,
                size: "0.001".into(),
                price: "50000".into(),
                tif: Tif::Alo,
                reduce_only: false,
                tp_sl: none(),
            }),
        ),
        (
            "limit buy with TP and SL",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-limit");
                h.fill(cx, "order-limit-price", "99000");
                h.fill(cx, "order-size", "0.01");
                h.click(cx, "order-tpsl");
                h.fill(cx, "order-tp-price", "110000");
                h.fill(cx, "order-sl-price", "90000");
            }),
            OrderIntent::Limit(LimitEntry {
                side: Side::Buy,
                size: "0.01".into(),
                price: "99000".into(),
                tif: Tif::Gtc,
                reduce_only: false,
                tp_sl: Some(AttachedTpSl {
                    tp_price: "110000".into(),
                    sl_price: "90000".into(),
                }),
            }),
        ),
        (
            "market buy with half the max size",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-market");
                h.click(cx, "order-size-pct-50");
            }),
            OrderIntent::Market(MarketEntry {
                side: Side::Buy,
                size: "0.75".into(),
                mark_px: "100000".into(),
                slippage_bps: 250.0,
                reduce_only: false,
                tp_sl: none(),
            }),
        ),
        (
            "stop market sell",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-stop-market");
                h.click(cx, "side-sell");
                h.fill(cx, "order-trigger-price", "95000");
                h.fill(cx, "order-size", "0.01");
            }),
            OrderIntent::Trigger(TriggerEntry {
                side: Side::Sell,
                size: "0.01".into(),
                tpsl: TpSl::Sl,
                trigger_price: "95000".into(),
                limit_price: None,
            }),
        ),
        (
            "take profit limit sell",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-tp-limit");
                h.click(cx, "side-sell");
                h.fill(cx, "order-trigger-price", "105000");
                h.fill(cx, "order-limit-price", "104900");
                h.fill(cx, "order-size", "0.01");
            }),
            OrderIntent::Trigger(TriggerEntry {
                side: Side::Sell,
                size: "0.01".into(),
                tpsl: TpSl::Tp,
                trigger_price: "105000".into(),
                limit_price: Some("104900".into()),
            }),
        ),
        (
            "scale buy over 5 orders",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-scale");
                h.click(cx, "side-buy");
                h.fill(cx, "order-size", "0.1");
                h.fill(cx, "order-scale-start", "90000");
                h.fill(cx, "order-scale-end", "95000");
                h.fill(cx, "order-scale-levels", "5");
            }),
            OrderIntent::Scale(ScaleEntry {
                side: Side::Buy,
                size: "0.1".into(),
                start_price: "90000".into(),
                end_price: "95000".into(),
                levels: Some(5.0),
                tif: Tif::Gtc,
                reduce_only: false,
            }),
        ),
        (
            "TWAP sell over 1h 30m without randomizing",
            Box::new(|h, cx| {
                h.choose_order_type(cx, "order-type-twap");
                h.click(cx, "side-sell");
                h.fill(cx, "order-size", "0.1");
                h.fill(cx, "order-twap-hours", "1");
                h.click(cx, "order-twap-randomize");
            }),
            OrderIntent::Twap(TwapEntry {
                side: Side::Sell,
                size: "0.1".into(),
                mark_px: "100000".into(),
                reduce_only: false,
                minutes: Some(90.0),
                randomize: false,
            }),
        ),
    ];

    for (index, (name, fill, intent)) in cases.drain(..).enumerate() {
        fill(&h, cx);
        let (text, disabled) = h.button(cx);
        assert!(
            !disabled,
            "{name}: button disabled ({text}), errors {:?}",
            h.label(cx, "order-errors")
        );
        h.exchange.reply(Ok(match intent {
            OrderIntent::Twap(_) => ExchangeResponse::Other {
                kind: "twapOrder".into(),
                data: serde_json::json!({ "status": { "running": { "twapId": 5 } } }),
            },
            _ => resting(index as u64 + 1),
        }));
        h.click(cx, "order-submit");
        let sent = h.exchange.sent();
        assert_eq!(sent.len(), index + 1, "{name}: one send");
        let last = sent.last().unwrap();
        assert_eq!(last.action, expected(&btc, &intent), "{name}");
        assert_eq!(
            last.signer,
            PrivateKey::from_hex(AGENT_KEY).unwrap().address(),
            "{name}: signed with the agent key"
        );
        assert!(
            !last.mainnet,
            "{name}: testnet sends carry no mainnet opt-in"
        );
        // A placed order clears the ticket, like `resetForm`.
        assert_eq!(h.input_text(cx, "order-size"), "", "{name}: ticket cleared");
    }
}

#[gpui_kit::test]
async fn the_button_follows_the_web_until_the_order_is_valid(cx: &mut TestAppContext) {
    let h = open(cx, "button", Network::Testnet);
    h.settle(cx);
    assert_eq!(h.button(cx), ("Connect Wallet".into(), false));
    h.click(cx, "order-submit");
    assert!(
        h.exists(cx, "connect-submit"),
        "Connect opens the account dialog"
    );
    cx.update_window(h.window, |_, window, cx| {
        gpui_kit::component::WindowExt::close_dialog(window, cx)
    })
    .unwrap();

    h.account.update(cx, |account, cx| {
        account.connect(
            Credentials::ApiWallet {
                address: ACCOUNT.into(),
                key: zeroize::Zeroizing::new(AGENT_KEY.to_owned()),
            },
            cx,
        )
    });
    h.settle(cx);
    // No account data and no `activeAssetData` yet.
    assert_eq!(h.button(cx), ("Checking margin…".into(), true));

    h.connect(cx);
    assert_eq!(h.button(cx), ("Place Long Order".into(), true));
    // The web lists what is missing from the start.
    assert_eq!(h.label(cx, "order-errors").as_deref(), Some("Enter size"));

    h.fill(cx, "order-size", "2");
    assert_eq!(h.input_text(cx, "order-size"), "2");
    let errors = h.label(cx, "order-errors").unwrap();
    assert_eq!(errors, "Exceeds max size");

    h.choose_order_type(cx, "order-type-limit");
    h.fill(cx, "order-size", "0.001");
    let errors = h.label(cx, "order-errors").unwrap();
    assert!(errors.contains("price"), "{errors}");
    h.fill(cx, "order-limit-price", "1000");
    let errors = h.label(cx, "order-errors").unwrap();
    assert!(errors.contains("$10"), "{errors}");
    h.fill(cx, "order-limit-price", "99000");
    assert_eq!(h.button(cx), ("Place Long Order".into(), false));

    h.click(cx, "side-sell");
    assert_eq!(h.button(cx), ("Place Short Order".into(), false));

    h.select(cx, "PURR/USDC");
    h.settle(cx);
    assert_eq!(
        h.input_text(cx, "order-size"),
        "",
        "a size typed for BTC is gone"
    );
    // A spot pair: Buy and Sell, no leverage, and this account holds no PURR to sell.
    assert_eq!(h.label(cx, "side-sell").as_deref(), Some("Sell"));
    assert!(!h.exists(cx, "leverage-button"));
    assert_eq!(h.button(cx), ("Deposit".into(), false));
}

#[gpui_kit::test]
async fn numbers_take_only_digits_and_one_point(cx: &mut TestAppContext) {
    let h = open(cx, "numbers", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-limit");
    // Each refused keystroke is dropped, as in the web's `NumberInput`; BTC sizes take 3 decimals.
    for (typed, shown) in [
        ("1e5", "15"),
        ("-3", "3"),
        ("12.5.1", "12.51"),
        ("0.0001234", "0.000"),
    ] {
        h.fill(cx, "order-size", typed);
        assert_eq!(h.input_text(cx, "order-size"), shown, "size {typed}");
    }
    h.fill(cx, "order-limit-price", "1e3");
    assert_eq!(h.input_text(cx, "order-limit-price"), "13");
    h.fill(cx, "order-limit-price", "98000.5");
    assert_eq!(h.input_text(cx, "order-limit-price"), "98000.5");
}

#[gpui_kit::test]
async fn a_book_click_fills_the_limit_price(cx: &mut TestAppContext) {
    let h = open(cx, "book", Network::Testnet);
    h.connect(cx);
    assert!(
        !h.exists(cx, "order-limit-price"),
        "market orders have no price"
    );
    h.draft
        .update(cx, |draft, cx| draft.set_price("ETH".into(), 1500., cx));
    h.settle(cx);
    assert!(
        !h.exists(cx, "order-limit-price"),
        "ignore prices from another market"
    );
    h.draft
        .update(cx, |draft, cx| draft.set_price("BTC".into(), 99123.5, cx));
    h.settle(cx);
    assert_eq!(h.input_text(cx, "order-limit-price"), "99123.5");
    assert!(
        h.draft.read_with(cx, |draft, _| draft.price().is_none()),
        "taken once"
    );
}

#[gpui_kit::test]
async fn empty_order_reply_does_not_invite_a_resubmit(cx: &mut TestAppContext) {
    let h = open(cx, "missing-reply", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-market");
    h.fill(cx, "order-size", "0.02");
    h.exchange.reply(Ok(ExchangeResponse::Order(Vec::new())));
    h.click(cx, "order-submit");
    let toasts = h.toasts(cx);
    assert_eq!(toasts.len(), 1);
    assert!(toasts[0].contains("Unknown"), "{toasts:?}");
    assert!(h.input_text(cx, "order-size").is_empty());
    assert_eq!(h.sent_actions().len(), 1);
}

#[gpui_kit::test]
async fn invalid_fill_size_is_never_reported_as_a_fill(cx: &mut TestAppContext) {
    let h = open(cx, "bad-fill", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-market");
    for (i, size) in ["0", "-1", "bad"].iter().enumerate() {
        h.fill(cx, "order-size", "0.02");
        h.exchange
            .reply(Ok(ExchangeResponse::Order(vec![OrderStatus::Filled {
                total_sz: (*size).into(),
                avg_px: "100150".into(),
                oid: 11,
                cloid: None,
            }])));
        h.click(cx, "order-submit");
        assert!(h.toasts(cx)[0].contains("Unknown"));
        h.click(cx, &format!("order-toast-{}-dismiss", i + 1));
    }
}

#[gpui_kit::test]
async fn a_twap_needs_a_running_id(cx: &mut TestAppContext) {
    let h = open(cx, "bad-twap", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-twap");
    h.fill(cx, "order-size", "0.1");
    h.fill(cx, "order-twap-hours", "1");
    h.exchange.reply(Ok(ExchangeResponse::Other {
        kind: "twapOrder".into(),
        data: serde_json::json!({ "status": { "running": null } }),
    }));
    h.click(cx, "order-submit");
    let toasts = h.toasts(cx);
    assert!(toasts[0].contains("Unknown"), "{toasts:?}");
    assert!(toasts[0].contains("Check the TWAP tab"), "{toasts:?}");
}

#[test]
fn a_cancel_needs_confirmation_for_every_order() {
    use super::{OrderResult, Reading, read_reply};
    use ht_hl::exchange::CancelStatus;

    let reading = Reading::Cancel { oids: vec![11, 12] };
    for count in [0, 1, 2, 3] {
        let reply = ExchangeResponse::Cancel(vec![CancelStatus::Success; count]);
        let result = read_reply(&reading, Ok(reply));
        if count == 2 {
            assert!(matches!(result, OrderResult::Placed { .. }));
        } else {
            assert!(matches!(result, OrderResult::Unknown(_)), "{result:?}");
        }
    }
}

#[gpui_kit::test]
async fn replies_become_the_web_toasts(cx: &mut TestAppContext) {
    let h = open(cx, "toasts", Network::Testnet);
    h.connect(cx);
    let send_market = |h: &Harness, cx: &mut TestAppContext| {
        h.choose_order_type(cx, "order-type-market");
        h.fill(cx, "order-size", "0.02");
        h.click(cx, "order-submit");
    };

    send_market(&h, cx);
    let toasts = h.toasts(cx);
    assert_eq!(toasts.len(), 1);
    assert!(toasts[0].contains("Sending"), "{toasts:?}");
    assert!(h.trading.read_with(cx, |t, _| t.is_submitting()));
    h.exchange
        .answer(Ok(ExchangeResponse::Order(vec![OrderStatus::Filled {
            total_sz: "0.02".into(),
            avg_px: "100150".into(),
            oid: 11,
            cloid: None,
        }])));
    h.settle(cx);
    assert_eq!(
        h.toasts(cx),
        vec!["BUY BTC · Filled · Size: 0.02 @ 100150".to_owned()]
    );
    // Success toasts leave on their own after 5 s, like the web.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(6));
    cx.run_until_parked();
    assert!(h.toasts(cx).is_empty());

    h.exchange
        .reply(Ok(ExchangeResponse::Order(vec![OrderStatus::Error(
            "Insufficient margin to place order. asset=3".into(),
        )])));
    send_market(&h, cx);
    let toasts = h.toasts(cx);
    assert_eq!(toasts.len(), 1);
    assert!(toasts[0].starts_with("BUY BTC · Failed"), "{toasts:?}");
    assert!(toasts[0].contains("Insufficient margin"), "{toasts:?}");
    assert_eq!(
        h.input_text(cx, "order-size"),
        "0.02",
        "a failure keeps the ticket"
    );
    h.click(cx, "order-toast-2-dismiss");
    assert!(h.toasts(cx).is_empty());

    h.exchange.reply(Err(ExchangeError::Rejected(
        "Too many extra agents for this account".into(),
    )));
    h.click(cx, "order-submit");
    let toasts = h.toasts(cx);
    assert!(
        toasts[0].contains("only a few named API wallets"),
        "{toasts:?}"
    );
    h.click(cx, "order-toast-3-dismiss");

    h.exchange.reply(Err(ExchangeError::Status {
        status: 502,
        body: "Bad Gateway".into(),
    }));
    h.click(cx, "order-submit");
    let toasts = h.toasts(cx);
    assert!(toasts[0].contains("Unknown"), "{toasts:?}");
    assert!(toasts[0].contains("Check open orders"), "{toasts:?}");
    assert_eq!(
        h.input_text(cx, "order-size"),
        "",
        "an unknown result clears the ticket"
    );
    h.click(cx, "order-toast-4-dismiss");

    h.choose_order_type(cx, "order-type-limit");
    h.fill(cx, "order-limit-price", "50000");
    h.fill(cx, "order-size", "0.001");
    h.exchange.reply(Ok(resting(12)));
    h.click(cx, "order-submit");
    assert_eq!(
        h.toasts(cx),
        vec!["BUY BTC · Placed · Size: 0.001 @ 50000".to_owned()]
    );
}

#[gpui_kit::test]
async fn mainnet_waits_for_the_users_yes(cx: &mut TestAppContext) {
    let h = open(cx, "mainnet", Network::Mainnet);
    h.connect(cx);
    let place = |h: &Harness, cx: &mut TestAppContext| {
        h.choose_order_type(cx, "order-type-limit");
        h.fill(cx, "order-limit-price", "50000");
        h.fill(cx, "order-size", "0.001");
        h.click(cx, "order-submit");
    };

    place(&h, cx);
    assert!(h.exists(cx, "mainnet-confirm"));
    assert!(
        h.exchange.sent().is_empty(),
        "nothing signed before the yes"
    );
    h.click(cx, "mainnet-confirm-cancel");
    assert!(!h.exists(cx, "mainnet-confirm"));
    assert!(h.exchange.sent().is_empty(), "cancel sends nothing");
    assert!(h.toasts(cx).is_empty());

    h.click(cx, "order-submit");
    assert!(
        h.exists(cx, "mainnet-confirm"),
        "asked again after a cancel"
    );
    h.exchange.reply(Ok(resting(1)));
    h.click(cx, "mainnet-confirm-send");
    let sent = h.exchange.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].mainnet, "sent with the session's opt-in");
    assert!(!h.exists(cx, "mainnet-confirm"));

    // Asked once per session.
    h.exchange.reply(Ok(resting(2)));
    place(&h, cx);
    assert!(!h.exists(cx, "mainnet-confirm"));
    assert_eq!(h.exchange.sent().len(), 2);
}

#[gpui_kit::test]
async fn leverage_and_margin_mode_go_out_as_update_leverage(cx: &mut TestAppContext) {
    let h = open(cx, "leverage", Network::Testnet);
    h.connect(cx);
    assert_eq!(
        h.label(cx, "leverage-button").as_deref(),
        Some("Cross · 10x")
    );
    h.click(cx, "leverage-button");
    h.click(cx, "margin-isolated");
    h.fill(cx, "leverage-input", "5");
    h.exchange.reply(Ok(ExchangeResponse::Default));
    h.click(cx, "leverage-apply");
    let btc = h.market(cx, "BTC");
    assert_eq!(
        h.sent_actions(),
        vec![L1Action::UpdateLeverage(UpdateLeverageAction {
            asset: btc.asset_id().get(),
            is_cross: false,
            leverage: 5,
        })]
    );
    assert!(
        h.toasts(cx).is_empty(),
        "a good change shows no toast, as on the web"
    );

    // Above the market's max clamps to it (20x here).
    h.click(cx, "leverage-button");
    h.fill(cx, "leverage-input", "50");
    h.exchange.reply(Ok(ExchangeResponse::Default));
    h.click(cx, "leverage-apply");
    let last = h.sent_actions().pop().unwrap();
    assert_eq!(
        last,
        L1Action::UpdateLeverage(UpdateLeverageAction {
            asset: btc.asset_id().get(),
            is_cross: true,
            leverage: 20,
        })
    );
}

/// The ticket's market price moves with the slippage setting, as the web's does.
#[gpui_kit::test]
async fn a_market_order_uses_the_slippage_setting(cx: &mut TestAppContext) {
    let preferences = cx.new(|_| Preferences::unsaved());
    cx.update(|cx| cx.set_global(PreferencesGlobal(preferences.clone())));
    preferences.update(cx, |preferences, cx| {
        preferences.set_slippage_percent(1., cx)
    });
    let h = open(cx, "slippage", Network::Testnet);
    h.connect(cx);
    let btc = h.market(cx, "BTC");
    let intent = |slippage_bps| {
        OrderIntent::Market(MarketEntry {
            side: Side::Buy,
            size: "0.02".into(),
            mark_px: "100000".into(),
            slippage_bps,
            reduce_only: false,
            tp_sl: None,
        })
    };
    h.choose_order_type(cx, "order-type-market");
    h.fill(cx, "order-size", "0.02");
    h.exchange.reply(Ok(resting(1)));
    h.click(cx, "order-submit");
    let sent = h.sent_actions();
    assert_eq!(sent, [expected(&btc, &intent(100.))]);
    assert_ne!(
        sent[0],
        expected(&btc, &intent(250.)),
        "1% prices the order apart from the 2.5% default"
    );
}

/// Hyperliquid fills a triggered market stop or take profit within its own 10%, not the
/// slippage setting, so the summary says so.
#[gpui_kit::test]
async fn market_triggers_show_the_exchange_slippage(cx: &mut TestAppContext) {
    let preferences = cx.new(|_| Preferences::unsaved());
    cx.update(|cx| cx.set_global(PreferencesGlobal(preferences.clone())));
    preferences.update(cx, |preferences, cx| {
        preferences.set_slippage_percent(0.1, cx)
    });
    let h = open(cx, "trigger-slippage", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-market");
    assert_eq!(
        h.label(cx, "order-summary-slippage").as_deref(),
        Some("0.1%")
    );
    for order_type in ["order-type-stop-market", "order-type-tp-market"] {
        h.choose_order_type(cx, order_type);
        assert_eq!(
            h.label(cx, "order-summary-slippage").as_deref(),
            Some("10% (set by Hyperliquid)"),
            "{order_type}"
        );
    }
    h.choose_order_type(cx, "order-type-stop-limit");
    assert_eq!(h.label(cx, "order-summary-slippage"), None);
}

/// Orders carry the builder fee only when the account approved at least that much; otherwise
/// they go without it, and the summary does not list it.
#[gpui_kit::test]
async fn the_builder_fee_rides_only_on_an_approved_account(cx: &mut TestAppContext) {
    for (name, max_builder_fee, carried) in [
        ("builder-more", Some(100), true),
        ("builder-less", Some(DEFAULT_BUILDER_FEE - 1), false),
        ("builder-never", Some(0), false),
        ("builder-unknown", None, false),
    ] {
        let h = open_with_builder(cx, name, Network::Testnet, max_builder_fee);
        h.connect(cx);
        h.choose_order_type(cx, "order-type-market");
        h.fill(cx, "order-size", "0.02");
        assert_eq!(
            h.label(cx, "order-summary-builder-fee").as_deref(),
            carried.then_some("0.01%"),
            "{name}"
        );
        h.exchange.reply(Ok(resting(1)));
        h.click(cx, "order-submit");
        let btc = h.market(cx, "BTC");
        let builder = carried.then(default_builder);
        let intent = OrderIntent::Market(MarketEntry {
            side: Side::Buy,
            size: "0.02".into(),
            mark_px: "100000".into(),
            slippage_bps: 250.,
            reduce_only: false,
            tp_sl: None,
        });
        let expected = build_plan(&btc, &intent)
            .unwrap()
            .into_action(&PlanId::from_bytes(PLAN), builder);
        assert_eq!(h.sent_actions(), vec![expected], "{name}");
    }
}

#[gpui_kit::test]
async fn the_leverage_editor_applies_only_to_the_asset_it_opened_for(cx: &mut TestAppContext) {
    let h = open(cx, "leverage-bound", Network::Testnet);
    h.connect(cx);
    h.click(cx, "leverage-button");
    h.click(cx, "margin-isolated");
    h.fill(cx, "leverage-input", "5");
    h.select(cx, "ETH");
    assert!(
        !h.exists(cx, "leverage-editor"),
        "a new market closes the BTC editor"
    );
    assert!(h.sent_actions().is_empty());

    // Reopened on ETH, Apply signs for ETH.
    h.click(cx, "leverage-button");
    h.fill(cx, "leverage-input", "3");
    h.exchange.reply(Ok(ExchangeResponse::Default));
    h.click(cx, "leverage-apply");
    let eth = h.market(cx, "ETH");
    assert_eq!(
        h.sent_actions(),
        vec![L1Action::UpdateLeverage(UpdateLeverageAction {
            asset: eth.asset_id().get(),
            is_cross: true,
            leverage: 3,
        })]
    );

    // An account change closes it too.
    h.click(cx, "leverage-button");
    assert!(h.exists(cx, "leverage-editor"));
    h.account.update(cx, |account, cx| account.disconnect(cx));
    cx.run_until_parked();
    assert!(!h.exists(cx, "leverage-editor"));
}

#[gpui_kit::test]
async fn an_old_reply_leaves_a_newer_ticket_alone(cx: &mut TestAppContext) {
    let h = open(cx, "settle-bound", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-market");
    h.fill(cx, "order-size", "0.02");
    h.click(cx, "order-submit");
    // While BTC is in flight the user moves on and types the next order.
    h.fill(cx, "order-size", "0.05");
    h.exchange.answer(Ok(resting(1)));
    h.settle(cx);
    assert_eq!(
        h.input_text(cx, "order-size"),
        "0.05",
        "the reply for 0.02 does not clear the 0.05 typed since"
    );
    assert_eq!(h.toasts(cx).len(), 1, "the BTC toast still shows");

    // Unchanged since submit: the reply clears it, as on the web.
    h.click(cx, "order-submit");
    h.exchange.answer(Ok(resting(2)));
    h.settle(cx);
    assert_eq!(h.input_text(cx, "order-size"), "");

    // The ETH draft belongs to another market even with identical inputs.
    h.choose_order_type(cx, "order-type-limit");
    h.fill(cx, "order-limit-price", "50000");
    h.fill(cx, "order-size", "0.001");
    h.click(cx, "order-submit");
    h.select(cx, "ETH");
    assert_eq!(h.input_text(cx, "order-limit-price"), "");
    h.fill(cx, "order-limit-price", "50000");
    h.fill(cx, "order-size", "0.001");
    h.exchange.answer(Ok(resting(3)));
    h.settle(cx);
    assert_eq!(h.input_text(cx, "order-limit-price"), "50000");
}

#[gpui_kit::test]
async fn switching_markets_clears_size_and_all_prices_including_hidden_fields(
    cx: &mut TestAppContext,
) {
    let h = open(cx, "switch-prices", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-limit");
    h.fill(cx, "order-limit-price", "95000");
    h.fill(cx, "order-size", "0.002");
    h.click(cx, "order-tpsl");
    h.fill(cx, "order-tp-price", "110000");
    h.fill(cx, "order-sl-price", "90000");
    h.choose_order_type(cx, "order-type-scale");
    h.fill(cx, "order-scale-start", "90000");
    h.fill(cx, "order-scale-end", "95000");
    h.choose_order_type(cx, "order-type-stop-market");
    h.fill(cx, "order-trigger-price", "95000");
    h.select(cx, "ETH");
    for id in [
        "order-size",
        "order-limit-price",
        "order-tp-price",
        "order-sl-price",
        "order-scale-start",
        "order-scale-end",
        "order-trigger-price",
    ] {
        assert_eq!(h.input_text(cx, id), "", "{id}");
    }
    assert!(h.sent_actions().is_empty());
}

#[gpui_kit::test]
async fn toasts_belong_to_the_account_that_sent_them(cx: &mut TestAppContext) {
    let h = open(cx, "settle-account", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-market");
    h.fill(cx, "order-size", "0.02");
    h.click(cx, "order-submit");
    assert_eq!(h.toasts(cx).len(), 1);
    h.account.update(cx, |account, cx| {
        account.disconnect(cx);
        account.connect(
            Credentials::ApiWallet {
                address: "0x00000000000000000000000000000000000000bb".into(),
                key: zeroize::Zeroizing::new(AGENT_KEY.to_owned()),
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        h.toasts(cx).is_empty(),
        "the old account's toast is not shown"
    );
    h.exchange.answer(Ok(resting(1)));
    h.settle(cx);
    assert!(
        h.toasts(cx).is_empty(),
        "nor is its reply, under the new account"
    );
}

#[gpui_kit::test]
async fn a_mainnet_write_waiting_for_its_yes_is_dropped_on_an_account_change(
    cx: &mut TestAppContext,
) {
    let h = open(cx, "mainnet-account", Network::Mainnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-limit");
    h.fill(cx, "order-limit-price", "50000");
    h.fill(cx, "order-size", "0.001");
    h.click(cx, "order-submit");
    assert!(h.exists(cx, "mainnet-confirm"));
    h.account.update(cx, |account, cx| {
        account.disconnect(cx);
        account.connect(
            Credentials::ApiWallet {
                address: "0x00000000000000000000000000000000000000bb".into(),
                key: zeroize::Zeroizing::new(AGENT_KEY.to_owned()),
            },
            cx,
        );
    });
    cx.run_until_parked();
    h.click(cx, "mainnet-confirm-send");
    assert!(
        h.exchange.sent().is_empty(),
        "the old account's order is not signed for the new one"
    );
    assert!(!h.exists(cx, "mainnet-confirm"));
}

/// "Mid" inserts the book mid, not the mark: a buy at a mark above the ask would cross.
#[gpui_kit::test]
async fn mid_inserts_the_book_mid(cx: &mut TestAppContext) {
    let h = open(cx, "mid", Network::Testnet);
    h.connect(cx);
    let send_btc = |h: &Harness, mid: Option<&str>| {
        h._markets
            .send(MarketsUpdate::Ctxs(vec![(
                "BTC".into(),
                AssetCtx {
                    mid_px: mid.map(str::to_owned),
                    ..ctx("102000", "95000", "900")
                },
            )]))
            .unwrap();
    };
    send_btc(&h, Some("100000.5"));
    h.settle(cx);
    h.choose_order_type(cx, "order-type-limit");
    let label = h.label(cx, "order-limit-price-mid").expect("a Mid button");
    assert!(label.starts_with("Mid 100000.5"), "{label}");
    h.click(cx, "order-limit-price-mid");
    assert!(
        h.input_text(cx, "order-limit-price")
            .starts_with("100000.5"),
        "{}",
        h.input_text(cx, "order-limit-price")
    );

    // No mid, no button: the mark is not a stand-in.
    send_btc(&h, None);
    h.settle(cx);
    assert!(!h.exists(cx, "order-limit-price-mid"));
}

/// The web's TWAP fields show the duration that will be signed: 90 typed in Minutes reads 59, and
/// 24 hours leaves no minutes.
#[gpui_kit::test]
async fn twap_fields_show_the_duration_that_is_signed(cx: &mut TestAppContext) {
    let h = open(cx, "twap-minutes", Network::Testnet);
    h.connect(cx);
    h.choose_order_type(cx, "order-type-twap");
    h.fill(cx, "order-twap-hours", "");
    h.fill(cx, "order-twap-minutes", "90");
    assert_eq!(h.input_text(cx, "order-twap-minutes"), "59");
    assert_eq!(h.input_text(cx, "order-twap-hours"), "");
    h.fill(cx, "order-twap-hours", "30");
    assert_eq!(h.input_text(cx, "order-twap-hours"), "24");
    assert_eq!(h.input_text(cx, "order-twap-minutes"), "");

    h.fill(cx, "order-twap-hours", "");
    h.fill(cx, "order-twap-minutes", "90");
    h.fill(cx, "order-size", "0.5");
    h.exchange.reply(Ok(ExchangeResponse::Default));
    h.click(cx, "order-submit");
    let Some(L1Action::TwapOrder(twap)) = h.sent_actions().pop() else {
        panic!("a TWAP was sent")
    };
    assert_eq!(twap.twap.minutes, 59, "signed as shown");
}
