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
use ht_core::order_plan::{MarketClose, OrderIntent, OrderType, PLAN_ID_BYTES, PlanId, build_plan};
use ht_core::order_result::{OrderOutcome, OrderResult};
use ht_core::signing::{Address, CancelAction, CancelWire, L1Action, PrivateKey, Tif};
use ht_core::wire_account::{ClearinghouseState, FrontendOpenOrder, UserFill};
use ht_hl::Network;
use ht_hl::exchange::ExchangeClient;
use ht_hl::info::{InfoClient, InfoError, InfoRequest};
use tokio::runtime::Runtime;

use super::actions::{OpenPosition, cancel, close_submission};
use super::ticket::{self, Connection, Form, Inputs};
use super::{HlExchange, ToastBody, Trading};
use crate::account::keystore::MemoryStore;
use crate::account::{Account, AccountState as Connected, Credentials, InfoAgentCheck};
use crate::markets::{Markets, MarketsUpdate};
use crate::store::{Settings, Store};

const COIN: &str = "BTC";
const WAIT: Duration = Duration::from_secs(10);
/// The first bytes of every plan id this suite signs, so a later run can tell its own orders and
/// fills from anything else on the account.
const SUITE_TAG: [u8; 4] = *b"htlv";

/// A plan id that starts with [`SUITE_TAG`].
fn suite_plan_id() -> PlanId {
    let mut bytes = [0u8; PLAN_ID_BYTES];
    bytes[..SUITE_TAG.len()].copy_from_slice(&SUITE_TAG);
    getrandom::fill(&mut bytes[SUITE_TAG.len()..]).expect("the OS has randomness");
    PlanId::from_bytes(bytes)
}

fn is_ours(cloid: Option<&str>) -> bool {
    let tag: String = SUITE_TAG.iter().map(|b| format!("{b:02x}")).collect();
    cloid.is_some_and(|cloid| cloid.to_ascii_lowercase().starts_with(&format!("0x{tag}")))
}

/// What the account holds in BTC when a run starts.
#[derive(Debug, PartialEq)]
enum Entry {
    Flat,
    /// Left by an earlier run of this suite: these orders, and the position if `close`.
    Ours {
        orders: Vec<u64>,
        close: bool,
    },
    /// Anything else. The run stops and touches nothing.
    Foreign(String),
}

/// `orders` are the account's BTC orders, `szi` its BTC position when not flat, `fills` its
/// recent fills. A position is this suite's when every BTC fill since it was last flat carries a
/// suite cloid.
fn entry(orders: &[FrontendOpenOrder], szi: Option<&str>, fills: &[UserFill]) -> Entry {
    if let Some(order) = orders.iter().find(|o| !is_ours(o.cloid.as_deref())) {
        return Entry::Foreign(format!(
            "the testnet account has a BTC order this suite did not place (oid {})",
            order.oid
        ));
    }
    let close = szi.is_some();
    if close {
        let mut fills: Vec<&UserFill> = fills.iter().filter(|f| f.coin == COIN).collect();
        fills.sort_by_key(|f| std::cmp::Reverse(f.time));
        let mut opened = false;
        for fill in fills {
            if !is_ours(fill.cloid.as_deref()) {
                return Entry::Foreign(format!(
                    "the testnet account's BTC position has a fill this suite did not send (tid {})",
                    fill.tid
                ));
            }
            if fill.start_position.parse::<f64>() == Ok(0.0) {
                opened = true;
                break;
            }
        }
        if !opened {
            return Entry::Foreign(
                "the testnet account holds a BTC position whose opening fill is not in its \
                 recent fills"
                    .into(),
            );
        }
    }
    if orders.is_empty() && !close {
        Entry::Flat
    } else {
        Entry::Ours {
            orders: orders.iter().map(|o| o.oid).collect(),
            close,
        }
    }
}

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

    fn fills(&self) -> Vec<UserFill> {
        self.read(InfoRequest::UserFills { user: self.user }, "userFills")
    }

    /// Readies a run: an account flat in BTC starts; this suite's own leftovers are cancelled
    /// and closed first; anything else stops the run before it touches the account.
    fn start(&self, market: &Market) {
        let szi = self.szi();
        let fills = if szi.is_some() {
            self.fills()
        } else {
            Vec::new()
        };
        match entry(&self.orders(), szi.as_deref(), &fills) {
            Entry::Flat => return,
            Entry::Ours { orders, close } => {
                println!(
                    "cleaning this suite's leftovers: {} BTC orders{}",
                    orders.len(),
                    if close { " and the BTC position" } else { "" }
                );
                self.cancel(market, &orders);
                if close {
                    self.close(market);
                }
            }
            Entry::Foreign(why) => panic!(
                "{why}. The live tests use a dedicated testnet account and never clear state \
                 they did not create: clear BTC on it by hand, then run again."
            ),
        }
        poll("BTC orders left by an earlier run to clear", || {
            self.orders().is_empty().then_some(())
        });
        poll("a BTC position left by an earlier run to close", || {
            self.szi().is_none().then_some(())
        });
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
    /// Only after [`Live::start`]: by then the account held nothing in BTC but this run's.
    fn clean(&self, market: &Market) {
        let orders: Vec<u64> = self.orders().iter().map(|o| o.oid).collect();
        self.cancel(market, &orders);
        self.close(market);
    }

    fn cancel(&self, market: &Market, oids: &[u64]) {
        if oids.is_empty() {
            return;
        }
        let key = PrivateKey::from_hex(&self.key_hex).expect("agent key parses");
        let action = L1Action::Cancel(CancelAction {
            cancels: oids
                .iter()
                .map(|oid| CancelWire {
                    asset: market.asset_id().get(),
                    oid: *oid,
                })
                .collect(),
            fast: false,
        });
        let client = ExchangeClient::new(Network::Testnet);
        let _ = self.runtime.block_on(client.send_l1(&key, &action));
    }

    /// A reduce-only market close of the whole BTC position, if any.
    fn close(&self, market: &Market) {
        let key = PrivateKey::from_hex(&self.key_hex).expect("agent key parses");
        let client = ExchangeClient::new(Network::Testnet);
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
            let action = plan.into_action(&suite_plan_id(), None);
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
    trading.read_with(cx, |trading, cx| {
        let toast = trading.toasts(cx).pop()?;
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

/// The ticket's plan for `form`, as the panel's submit builds it; with no builder fee when
/// `unbuilt`, as for an account that never approved it.
fn ticket_submission(
    form: &Form,
    market: &Market,
    mid: &str,
    unbuilt: bool,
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
    let mut stamp = trading.read_with(cx, |trading, cx| trading.stamp(cx));
    if unbuilt {
        stamp.builder = None;
    }
    ticket::submission(
        form,
        &ticket,
        market,
        mid,
        Settings::default().slippage_bps(),
        &stamp,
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

/// The order scenario's `.prep` hook: the run starts only on an account flat in BTC (or holding
/// this suite's own leftovers, which it clears). Not named `live_`, so `verify.sh --live` does not
/// run it on its own.
#[test]
#[ignore]
fn testnet_btc_entry_check() {
    let _account = account();
    let (live, _, market) = live();
    live.start(&market);
    println!("BTC: no position, no open orders");
}

/// The order scenario's `.after` hook: cancels BTC orders and closes a BTC position the run left
/// (its `.prep` checked the account was flat), then checks the account is flat in BTC. Not named
/// `live_`, so `verify.sh --live` never runs it outside a scenario.
#[test]
#[ignore]
fn testnet_btc_cleanup() {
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
    live.start(&market);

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
        account.read_with(cx, |account, _| match account.state() {
            Connected::Connected(_) => true,
            // The error text can name the signer: only its kind is shown.
            Connected::Failed(error) => panic!(
                "the testnet account did not connect: {}",
                match error {
                    crate::account::ConnectError::Check(_) =>
                        "Hyperliquid did not answer the check",
                    crate::account::ConnectError::NotApproved => "the agent is not approved",
                    _ => "the credentials were refused",
                }
            ),
            _ => false,
        })
    });
    let trading = cx.new(|_| Trading::new(account.clone(), Arc::new(suite_plan_id)));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tx.send(MarketsUpdate::Model(model)).unwrap();
    let markets = cx.new(|cx| Markets::new(rx, cx));
    cx.run_until_parked();
    let sz_decimals = market.sz_decimals();

    // 1. An ALO limit buy at half the mid: it rests and cannot fill. It goes without the builder
    // fee, as an account that never approved it sends orders, so testnet checks that signature.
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
    let submission = ticket_submission(&form, market, &mid, true, &trading, cx);
    assert!(
        matches!(&submission.action, L1Action::Order(order) if order.builder.is_none()),
        "the ALO buy carries no builder"
    );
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
    let failed = trading.read_with(cx, |trading, cx| {
        trading
            .toasts(cx)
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
    let toasts_before = trading.read_with(cx, |trading, cx| trading.toasts(cx).len());
    let submission = ticket_submission(&form, market, &mid, false, &trading, cx);
    trading.update(cx, |trading, cx| trading.submit(submission, cx));
    wait_until(cx, "the market order's reply", |cx| {
        trading.read_with(cx, |trading, cx| trading.toasts(cx).len() > toasts_before)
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
    let stamp = trading.read_with(cx, |trading, cx| trading.stamp(cx));
    let submission = close_submission(&position, false, Settings::default().slippage_bps(), &stamp)
        .expect("a close builds");
    let toasts_before = trading.read_with(cx, |trading, cx| trading.toasts(cx).len());
    trading.update(cx, |trading, cx| trading.submit(submission, cx));
    wait_until(cx, "the close's reply", |cx| {
        trading.read_with(cx, |trading, cx| trading.toasts(cx).len() > toasts_before)
    });
    let body = trading.read_with(cx, |trading, cx| trading.toasts(cx).pop().unwrap().body);
    println!("market close: {}", kind(&body));
    assert_eq!(kind(&body), "success", "the reduce-only close fills");
    poll("the position to close", || {
        live.szi().is_none().then_some(())
    });
}

#[cfg(test)]
mod entry_tests {
    use serde_json::json;

    use super::*;

    fn order(oid: u64, cloid: Option<&str>) -> FrontendOpenOrder {
        serde_json::from_value(json!({
            "coin": "BTC", "side": "B", "limitPx": "40000", "sz": "0.001", "oid": oid,
            "timestamp": 1, "origSz": "0.001", "triggerCondition": "N/A", "isTrigger": false,
            "triggerPx": "0.0", "children": [], "isPositionTpsl": false, "reduceOnly": false,
            "orderType": "Limit", "tif": "Alo", "cloid": cloid,
        }))
        .unwrap()
    }

    fn fill(time: u64, start: &str, cloid: Option<&str>) -> UserFill {
        serde_json::from_value(json!({
            "coin": "BTC", "px": "80000", "sz": "0.001", "side": "B", "time": time,
            "startPosition": start, "dir": "Open Long", "closedPnl": "0", "hash": "0x0",
            "oid": time, "crossed": true, "fee": "0", "tid": time, "feeToken": "USDC",
            "twapId": null, "cloid": cloid,
        }))
        .unwrap()
    }

    /// A cloid as the exchange writes it: `0x`, the plan id, the leg.
    fn ours() -> String {
        format!("0x{}0000", suite_plan_id())
    }

    #[test]
    fn a_flat_account_starts() {
        assert_eq!(entry(&[], None, &[]), Entry::Flat);
    }

    #[test]
    fn only_this_suites_leftovers_are_cleaned() {
        let mine = ours();
        assert_eq!(
            entry(&[order(1, Some(&mine))], None, &[]),
            Entry::Ours {
                orders: vec![1],
                close: false
            }
        );
        // The position opened from flat by this suite's fills, then added to by them.
        let fills = [
            fill(3, "0.002", Some(&mine)),
            fill(2, "0.001", Some(&mine)),
            fill(1, "0.0", Some(&mine)),
            fill(0, "0.0", None),
        ];
        assert_eq!(
            entry(&[], Some("0.003"), &fills),
            Entry::Ours {
                orders: vec![],
                close: true
            }
        );
    }

    #[test]
    fn anything_else_stops_the_run_untouched() {
        let mine = ours();
        let foreign = format!("0x{}", "ab".repeat(16));
        assert!(matches!(
            entry(
                &[order(1, Some(&mine)), order(2, Some(&foreign))],
                None,
                &[]
            ),
            Entry::Foreign(_)
        ));
        assert!(matches!(
            entry(&[order(1, None)], None, &[]),
            Entry::Foreign(_)
        ));
        // A fill since the position was last flat that this suite did not send.
        let fills = [fill(2, "0.001", None), fill(1, "0.0", Some(&mine))];
        assert!(matches!(
            entry(&[], Some("0.002"), &fills),
            Entry::Foreign(_)
        ));
        // No fill shows where the position started.
        let fills = [fill(2, "0.001", Some(&mine))];
        assert!(matches!(
            entry(&[], Some("0.002"), &fills),
            Entry::Foreign(_)
        ));
    }
}
