//! The order lifecycle on testnet through the app's own pipeline: the ticket's plan
//! (`ticket::derive` and `ticket::submission`), the account panels' cancel and close, and
//! `Trading::submit` with the connected account's agent key and the real exchange client.
//! Run with `scripts/verify.sh --live`, which points `HT_TESTNET_ENV_FILE` at the web app's
//! `.env.local`. Keys and the account address are never printed: asserts carry fixed messages,
//! and exchange error text (which can name the signer) is reduced to its kind.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, Entity, TestAppContext};
use ht_core::account::{AccountState, QuoteCheck};
use ht_core::market::{Market, parse_markets};
use ht_core::order_format::Side;
use ht_core::order_plan::{MarketClose, OrderIntent, OrderType, build_plan};
use ht_core::order_result::{OrderOutcome, OrderResult};
use ht_core::signing::{Address, CancelAction, CancelWire, L1Action, PrivateKey, Tif};
use ht_core::wire_account::{ClearinghouseState, FrontendOpenOrder};
use ht_hl::Network;
use ht_hl::exchange::ExchangeClient;
use ht_hl::info::{InfoClient, InfoError, InfoRequest};
use tokio::runtime::Runtime;

use super::actions::{OpenPosition, cancel, close_submission};
use super::ticket::{self, Connection, Form, Inputs};
use super::{HlExchange, ToastBody, Trading, random_plan_id};
use crate::account::keystore::MemoryStore;
use crate::account::{Account, AccountState as Connected, Credentials, InfoAgentCheck};
use crate::markets::{Markets, MarketsUpdate};
use crate::store::{Settings, Store};

const COIN: &str = "BTC";
const WAIT: Duration = Duration::from_secs(10);

/// Both tests trade one testnet account, and cargo runs tests in parallel: one at a time.
static ACCOUNT: Mutex<()> = Mutex::new(());

fn account() -> MutexGuard<'static, ()> {
    ACCOUNT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn testnet_env() -> HashMap<String, String> {
    let path = std::env::var("HT_TESTNET_ENV_FILE")
        .expect("HT_TESTNET_ENV_FILE is not set (scripts/verify.sh --live sets it)");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("cannot read the testnet env file at HT_TESTNET_ENV_FILE"));
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            (key.trim().to_owned(), value.to_owned())
        })
        .collect()
}

fn var(env: &HashMap<String, String>, name: &str) -> String {
    env.get(name)
        .cloned()
        .unwrap_or_else(|| panic!("{name} is missing from the testnet env file"))
}

/// The REST reads the test checks against, on its own runtime.
struct Live {
    runtime: Runtime,
    info: InfoClient,
    user: Address,
    key_hex: String,
}

impl Live {
    /// One info read. Testnet answers bursts with 429, which is the server pacing this test,
    /// not a failed check: wait and ask again, up to about 30 s.
    fn read<T: serde::de::DeserializeOwned>(&self, request: InfoRequest, what: &str) -> T {
        let mut delay = Duration::from_millis(500);
        for _ in 0..6 {
            match self.runtime.block_on(self.info.request(&request)) {
                Err(InfoError::Status { status: 429, .. }) => {
                    std::thread::sleep(delay);
                    delay *= 2;
                }
                result => return result.unwrap_or_else(|_| panic!("testnet {what} answers")),
            }
        }
        panic!("testnet {what} kept answering 429")
    }

    fn mid(&self) -> String {
        let mids: HashMap<String, String> = self.read(InfoRequest::AllMids, "allMids");
        mids.get(COIN).cloned().expect("testnet has a BTC mid")
    }

    fn orders(&self) -> Vec<FrontendOpenOrder> {
        let orders: Vec<FrontendOpenOrder> = self.read(
            InfoRequest::FrontendOpenOrders { user: self.user },
            "frontendOpenOrders",
        );
        orders.into_iter().filter(|o| o.coin == COIN).collect()
    }

    fn szi(&self) -> Option<String> {
        let state: ClearinghouseState = self.read(
            InfoRequest::ClearinghouseState { user: self.user },
            "clearinghouseState",
        );
        state
            .asset_positions
            .into_iter()
            .map(|asset| asset.position)
            .find(|p| p.coin == COIN)
            .map(|p| p.szi)
            .filter(|szi| szi.parse::<f64>().is_ok_and(|n| n != 0.0))
    }

    fn position(&self, market: &Market) -> Option<OpenPosition> {
        let state: ClearinghouseState = self.read(
            InfoRequest::ClearinghouseState { user: self.user },
            "clearinghouseState",
        );
        let p = state
            .asset_positions
            .into_iter()
            .map(|asset| asset.position)
            .find(|p| p.coin == COIN)?;
        let szi: f64 = p.szi.parse().ok()?;
        (szi != 0.0).then(|| OpenPosition {
            coin: COIN.into(),
            market: market.clone(),
            is_long: szi > 0.0,
            size: p.szi.trim_start_matches('-').to_owned(),
            entry_px: p.entry_px.parse().unwrap_or(f64::NAN),
            mid_px: self.mid(),
            unrealized_pnl: p.unrealized_pnl.parse().unwrap_or(f64::NAN),
            roe: p.return_on_equity.clone(),
            tp_price: None,
            sl_price: None,
        })
    }

    /// Cancels every BTC order and closes any BTC position, outside the app, so a failed run
    /// never leaves anything behind. Reduce-only, so it can only shrink the account's exposure.
    fn clean(&self, market: &Market) {
        let key = PrivateKey::from_hex(&self.key_hex).expect("agent key parses");
        let client = ExchangeClient::new(Network::Testnet);
        let orders = self.orders();
        if !orders.is_empty() {
            let action = L1Action::Cancel(CancelAction {
                cancels: orders
                    .iter()
                    .map(|o| CancelWire {
                        asset: market.asset_id().get(),
                        oid: o.oid,
                    })
                    .collect(),
                fast: false,
            });
            let _ = self.runtime.block_on(client.send_l1(&key, &action));
        }
        if let Some(position) = self.position(market) {
            let plan = build_plan(
                market,
                &OrderIntent::MarketClose(MarketClose {
                    size: position.size.clone(),
                    is_long: position.is_long,
                    mark_px: position.mid_px.clone(),
                    slippage_bps: Settings::default().slippage_bps(),
                }),
            )
            .expect("a close plan builds");
            let action = plan.into_action(&random_plan_id(), None);
            let _ = self.runtime.block_on(client.send_l1(&key, &action));
        }
    }
}

/// Runs the app's tasks until `done` holds or `WAIT` passes. Replies come from the network
/// thread, so this waits in real time.
fn wait_until(
    cx: &mut TestAppContext,
    what: &str,
    mut done: impl FnMut(&mut TestAppContext) -> bool,
) {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(start.elapsed() < WAIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn poll<T>(what: &str, mut read: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(start.elapsed() < WAIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The last toast's settled result, once it has one. Error text is not returned: it can name
/// the signer.
fn settled(trading: &Entity<Trading>, cx: &mut TestAppContext) -> Option<ToastBody> {
    trading.read_with(cx, |trading, _| {
        let toast = trading.toasts().last()?;
        match &toast.body {
            ToastBody::Order { result: None, .. } => None,
            body => Some(body.clone()),
        }
    })
}

fn kind(body: &ToastBody) -> &'static str {
    match body {
        ToastBody::Order {
            result: Some(result),
            ..
        } => match result {
            OrderResult::Placed {
                outcome: OrderOutcome::Filled,
                ..
            } => "filled",
            OrderResult::Placed {
                outcome: OrderOutcome::Resting,
                ..
            } => "resting",
            OrderResult::Placed { .. } => "placed",
            OrderResult::Failed(_) => "failed",
            OrderResult::Canceled(_) => "canceled",
            OrderResult::Unknown(_) => "unknown",
            OrderResult::NotSent(_) => "not sent",
        },
        ToastBody::Order { result: None, .. } => "sending",
        ToastBody::Message { success: true, .. } => "success",
        ToastBody::Message { success: false, .. } => "failure",
    }
}

/// The ticket's plan for `form`, as the panel's submit builds it.
fn ticket_submission(
    form: &Form,
    market: &Market,
    mid: &str,
    trading: &Entity<Trading>,
    cx: &mut TestAppContext,
) -> super::Submission {
    let ticket = ticket::derive(
        form,
        &Inputs {
            market: Some(market),
            mark_px: Some(mid),
            connection: Connection::Connected,
            account: &AccountState::Loading,
            quote: &QuoteCheck::Waiting,
            position_szi: None,
            submitting: false,
        },
    );
    let plan_id = trading.read_with(cx, |trading, _| trading.plan_id());
    ticket::submission(
        form,
        &ticket,
        market,
        mid,
        Settings::default().slippage_bps(),
        &plan_id,
    )
    .expect("the ticket builds a plan")
}

/// The smallest size worth $11 at `price` (the exchange's minimum is $10).
fn min_size(price: f64, sz_decimals: u32) -> String {
    let scale = 10f64.powi(sz_decimals as i32);
    let size = (11.0 / price * scale).ceil() / scale;
    ht_core::big::js_number_to_fixed(size, sz_decimals)
}

fn live() -> (Live, Arc<ht_core::market::MarketModel>, Market) {
    let env = testnet_env();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime builds");
    // The parse error would echo the value, so it is dropped.
    let user = Address::parse(&var(&env, "HL_TESTNET_PRINCIPAL_ADDRESS"))
        .unwrap_or_else(|_| panic!("the principal is not an address"));
    let live = Live {
        info: InfoClient::new(Network::Testnet),
        user,
        key_hex: var(&env, "HL_TESTNET_AGENT_KEY"),
        runtime,
    };
    let payloads = live
        .runtime
        .block_on(crate::hl::load_meta(&live.info))
        .expect("testnet meta loads");
    let model = Arc::new(parse_markets(&payloads));
    let market = model.market(COIN).expect("testnet lists BTC").clone();
    (live, model, market)
}

/// Cancels BTC orders and closes a BTC position left by an interrupted run (the order
/// scenario's `.after` hook runs it), then checks the account is flat in BTC.
#[test]
#[ignore]
fn live_testnet_btc_is_flat() {
    let _account = account();
    let (live, _, market) = live();
    live.clean(&market);
    poll("BTC orders to clear", || {
        live.orders().is_empty().then_some(())
    });
    poll("the BTC position to close", || {
        live.szi().is_none().then_some(())
    });
    println!("BTC: no position, no open orders");
}

#[gpui_kit::test]
#[ignore]
async fn live_testnet_order_lifecycle(cx: &mut TestAppContext) {
    // Replies arrive from the network thread, so the run cannot be deterministic.
    cx.executor().allow_parking();
    let _account = account();
    let (live, model, market) = live();
    live.clean(&market);
    poll("BTC orders left from an earlier run to clear", || {
        live.orders().is_empty().then_some(())
    });
    poll("a BTC position left from an earlier run to close", || {
        live.szi().is_none().then_some(())
    });

    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        lifecycle(cx, &live, &market, model.clone());
    }));
    live.clean(&market);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
    assert!(live.orders().is_empty(), "the run left BTC orders");
    assert!(live.szi().is_none(), "the run left a BTC position");
    println!("final: no BTC position, no BTC open orders");
}

fn lifecycle(
    cx: &mut TestAppContext,
    live: &Live,
    market: &Market,
    model: Arc<ht_core::market::MarketModel>,
) {
    let dir = std::env::temp_dir().join(format!("ht-desktop-live-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let handle = live.runtime.handle().clone();
    let account = cx.new(|cx| {
        Account::new(
            Network::Testnet,
            Store::in_dir(&dir),
            Arc::<MemoryStore>::default(),
            Arc::new(InfoAgentCheck {
                runtime: handle.clone(),
                info: live.info.clone(),
            }),
            Arc::new(HlExchange::new(handle.clone(), Network::Testnet)),
            cx,
        )
    });
    account.update(cx, |account, cx| {
        account.connect(
            Credentials::ApiWallet {
                address: var(&testnet_env(), "HL_TESTNET_PRINCIPAL_ADDRESS"),
                key: zeroize::Zeroizing::new(live.key_hex.clone()),
            },
            cx,
        )
    });
    wait_until(cx, "the account to connect", |cx| {
        account.read_with(cx, |account, _| {
            matches!(account.state(), Connected::Connected(_))
        })
    });
    let trading = cx.new(|_| Trading::new(account.clone(), Arc::new(random_plan_id)));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tx.send(MarketsUpdate::Model(model)).unwrap();
    let markets = cx.new(|cx| Markets::new(rx, cx));
    cx.run_until_parked();
    let sz_decimals = market.sz_decimals();

    // 1. An ALO limit buy at half the mid: it rests and cannot fill.
    let mid = live.mid();
    let price = (mid.parse::<f64>().unwrap() * 0.5).floor();
    let price_text = ht_core::big::js_number_string(price);
    let mut form = Form {
        side: Side::Buy,
        tif: Tif::Alo,
        limit_price: price_text.clone(),
        ..Form::default()
    };
    form.set_order_type(OrderType::Limit);
    ticket::set_size(&mut form, Some(market), min_size(price, sz_decimals));
    let submission = ticket_submission(&form, market, &mid, &trading, cx);
    trading.update(cx, |trading, cx| trading.submit(submission, cx));
    wait_until(cx, "the limit order's reply", |cx| {
        settled(&trading, cx).is_some()
    });
    let body = settled(&trading, cx).unwrap();
    println!(
        "limit buy {} BTC @ {price_text} ALO: {}",
        form.size,
        kind(&body)
    );
    assert_eq!(kind(&body), "resting", "the ALO limit buy rests");
    let order = poll("the order in openOrders", || {
        live.orders()
            .into_iter()
            .find(|o| o.limit_px.parse::<f64>().ok() == Some(price))
    });
    println!(
        "openOrders: oid {} {} {} @ {}",
        order.oid, order.side, order.orig_sz, order.limit_px
    );

    // 2. Cancel it as the open orders row does.
    let submission = markets
        .read_with(cx, |markets, _| cancel(&[(COIN, order.oid)], markets))
        .expect("a cancel builds");
    trading.update(cx, |trading, cx| trading.submit(submission, cx));
    wait_until(cx, "the cancel's reply", |cx| {
        trading.read_with(cx, |trading, _| trading.cancelling_oids().is_empty())
    });
    let failed = trading.read_with(cx, |trading, _| {
        trading
            .toasts()
            .iter()
            .any(|t| matches!(t.body, ToastBody::Message { success: false, .. }))
    });
    assert!(!failed, "the cancel was refused");
    poll("the order to leave openOrders", || {
        (!live.orders().iter().any(|o| o.oid == order.oid)).then_some(())
    });
    println!("cancel oid {}: gone from openOrders", order.oid);

    // 3. A tiny market buy from the ticket.
    let mid = live.mid();
    let mut form = Form {
        side: Side::Buy,
        ..Form::default()
    };
    form.set_order_type(OrderType::Market);
    ticket::set_size(
        &mut form,
        Some(market),
        min_size(mid.parse().unwrap(), sz_decimals),
    );
    let toasts_before = trading.read_with(cx, |trading, _| trading.toasts().len());
    let submission = ticket_submission(&form, market, &mid, &trading, cx);
    trading.update(cx, |trading, cx| trading.submit(submission, cx));
    wait_until(cx, "the market order's reply", |cx| {
        trading.read_with(cx, |trading, _| trading.toasts().len() > toasts_before)
            && settled(&trading, cx).is_some()
    });
    let body = settled(&trading, cx).unwrap();
    let avg = match &body {
        ToastBody::Order { label, .. } => label.price.clone().unwrap_or_default(),
        ToastBody::Message { .. } => String::new(),
    };
    println!("market buy {} BTC: {} at avg {avg}", form.size, kind(&body));
    assert_eq!(kind(&body), "filled", "the market buy fills");

    // 4. Close the size the exchange reports, as the position row's Market Close does.
    let position = poll("the BTC position", || live.position(market));
    let side = if position.is_long { "long" } else { "short" };
    println!("position: {side} {} BTC", position.size);
    let plan_id = trading.read_with(cx, |trading, _| trading.plan_id());
    let submission = close_submission(
        &position,
        false,
        Settings::default().slippage_bps(),
        &plan_id,
    )
    .expect("a close builds");
    let toasts_before = trading.read_with(cx, |trading, _| trading.toasts().len());
    trading.update(cx, |trading, cx| trading.submit(submission, cx));
    wait_until(cx, "the close's reply", |cx| {
        trading.read_with(cx, |trading, _| trading.toasts().len() > toasts_before)
    });
    let body = trading.read_with(cx, |trading, _| {
        trading.toasts().last().unwrap().body.clone()
    });
    println!("market close: {}", kind(&body));
    assert_eq!(kind(&body), "success", "the reduce-only close fills");
    poll("the position to close", || {
        live.szi().is_none().then_some(())
    });
}
