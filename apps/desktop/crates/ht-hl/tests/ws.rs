//! The websocket client against a local fake Hyperliquid server that replays recorded mainnet frames.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use ht_hl::ws::types::{L2Book, WsData, parse_frame};
use ht_hl::ws::user::UserData;
use ht_hl::ws::{ConnectionState, WsClient, WsConfig};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

const WAIT: Duration = Duration::from_secs(5);

enum Out {
    Text(String),
    Drop,
}

/// Accepts any number of connections. Acks subscribes, answers pings while `answer_pings` is set,
/// and reports every client frame as `(connection index, frame)`.
struct FakeServer {
    url: String,
    received: mpsc::UnboundedReceiver<(usize, Value)>,
    connections: Arc<Mutex<Vec<mpsc::UnboundedSender<Out>>>>,
    answer_pings: Arc<AtomicBool>,
}

impl FakeServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (received_tx, received) = mpsc::unbounded_channel();
        let connections: Arc<Mutex<Vec<mpsc::UnboundedSender<Out>>>> = Arc::default();
        let answer_pings = Arc::new(AtomicBool::new(true));
        let (conns, pings) = (connections.clone(), answer_pings.clone());
        tokio::spawn(async move {
            loop {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
                let (out_tx, mut out_rx) = mpsc::unbounded_channel();
                let index = {
                    let mut conns = conns.lock().unwrap();
                    conns.push(out_tx);
                    conns.len() - 1
                };
                let (received_tx, pings) = (received_tx.clone(), pings.clone());
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            message = socket.next() => {
                                let Some(Ok(Message::Text(text))) = message else { return };
                                let frame: Value = serde_json::from_str(&text).unwrap();
                                let reply = match frame["method"].as_str() {
                                    Some("ping") if pings.load(Ordering::SeqCst) => Some(json!({ "channel": "pong" })),
                                    Some("subscribe") => Some(json!({
                                        "channel": "subscriptionResponse",
                                        "data": { "method": "subscribe", "subscription": frame["subscription"] },
                                    })),
                                    _ => None,
                                };
                                if let Some(reply) = reply {
                                    socket.send(Message::text(reply.to_string())).await.ok();
                                }
                                received_tx.send((index, frame)).ok();
                            }
                            out = out_rx.recv() => match out {
                                Some(Out::Text(text)) => { socket.send(Message::text(text)).await.unwrap(); }
                                Some(Out::Drop) | None => return,
                            },
                        }
                    }
                });
            }
        });
        Self {
            url,
            received,
            connections,
            answer_pings,
        }
    }

    fn config(&self) -> WsConfig {
        WsConfig::with_url(&self.url)
    }

    fn send(&self, connection: usize, text: &str) {
        self.connections.lock().unwrap()[connection]
            .send(Out::Text(text.to_owned()))
            .unwrap();
    }

    fn drop_connection(&self, connection: usize) {
        self.connections.lock().unwrap()[connection]
            .send(Out::Drop)
            .unwrap();
    }

    async fn next_frame(&mut self) -> (usize, Value) {
        timeout(WAIT, self.received.recv())
            .await
            .expect("client sent a frame")
            .unwrap()
    }

    /// Client frames that arrive within `window`.
    async fn frames_within(&mut self, window: Duration) -> Vec<(usize, Value)> {
        let mut frames = Vec::new();
        let deadline = tokio::time::Instant::now() + window;
        while let Ok(Some(frame)) = tokio::time::timeout_at(deadline, self.received.recv()).await {
            frames.push(frame);
        }
        frames
    }
}

fn fixture(channel: &str, index: usize) -> String {
    let path = format!(
        "{}/tests/fixtures/{channel}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .nth(index)
        .unwrap()
        .to_owned()
}

fn recorded_book(index: usize) -> L2Book {
    match parse_frame(&fixture("l2Book", index)).unwrap() {
        ht_hl::ws::types::ServerFrame::Data(WsData::L2Book(book)) => book,
        other => panic!("not a book: {other:?}"),
    }
}

fn subscribe(subscription: Value) -> Value {
    json!({ "method": "subscribe", "subscription": subscription })
}

fn unsubscribe(subscription: Value) -> Value {
    json!({ "method": "unsubscribe", "subscription": subscription })
}

fn btc_book() -> Value {
    json!({ "type": "l2Book", "coin": "BTC", "nSigFigs": null, "mantissa": null })
}

fn btc_trades() -> Value {
    json!({ "type": "trades", "coin": "BTC" })
}

async fn wait_for_state(
    state: &mut watch::Receiver<ConnectionState>,
    want: impl Fn(&ConnectionState) -> bool,
) {
    timeout(WAIT, state.wait_for(want))
        .await
        .expect("state reached in time")
        .unwrap();
}

async fn wait_for_stale(feed_stale: &mut watch::Receiver<bool>, want: bool) {
    timeout(WAIT, feed_stale.wait_for(|stale| *stale == want))
        .await
        .expect("staleness changed in time")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn identical_subscriptions_share_one_server_subscription_until_the_last_drops() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let mut first = client.l2_book("BTC", None, None);
    let mut second = client.l2_book("BTC", None, None);

    assert_eq!(server.next_frame().await, (0, subscribe(btc_book())));
    assert_eq!(server.frames_within(Duration::from_millis(300)).await, []);

    server.send(0, &fixture("l2Book", 0));
    let expected = recorded_book(0);
    assert_eq!(
        timeout(WAIT, first.recv()).await.unwrap(),
        Some(expected.clone())
    );
    assert_eq!(timeout(WAIT, second.recv()).await.unwrap(), Some(expected));

    drop(first);
    assert_eq!(
        server.frames_within(Duration::from_millis(300)).await,
        [],
        "one feed is still live"
    );
    drop(second);
    assert_eq!(server.next_frame().await, (0, unsubscribe(btc_book())));
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_drop_it_reconnects_and_resubscribes_only_live_subscriptions() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let mut state = client.watch_state();
    let mut book = client.l2_book("BTC", None, None);
    let trades = client.trades("BTC");

    let mut first = vec![server.next_frame().await, server.next_frame().await];
    first.sort_by_key(|(_, frame)| frame.to_string());
    assert_eq!(
        first,
        [(0, subscribe(btc_book())), (0, subscribe(btc_trades()))]
    );
    server.send(0, &fixture("l2Book", 0));
    assert_eq!(
        timeout(WAIT, book.recv()).await.unwrap(),
        Some(recorded_book(0))
    );
    assert!(!book.is_stale());

    drop(trades);
    assert_eq!(server.next_frame().await, (0, unsubscribe(btc_trades())));

    let mut stale = book.watch_stale();
    server.drop_connection(0);
    wait_for_state(&mut state, |s| {
        matches!(s, ConnectionState::Backoff { attempt: 1, .. })
    })
    .await;
    wait_for_stale(&mut stale, true).await;
    wait_for_state(&mut state, |s| *s == ConnectionState::Open).await;

    assert_eq!(server.next_frame().await, (1, subscribe(btc_book())));
    assert_eq!(
        server.frames_within(Duration::from_millis(300)).await,
        [],
        "trades was released, not re-sent"
    );

    server.send(1, &fixture("l2Book", 1));
    assert_eq!(
        timeout(WAIT, book.recv()).await.unwrap(),
        Some(recorded_book(1))
    );
    wait_for_stale(&mut stale, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn frames_reach_only_the_subscriptions_they_match() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let mut btc_minute = client.candle("BTC", "1m");
    let mut btc_hour = client.candle("BTC", "1h");
    let mut eth_book = client.l2_book("ETH", None, None);
    let mut btc_trades = client.trades("BTC");
    let mut mids = client.all_mids(None);
    let mut dex_mids = client.all_mids(Some("xyz"));
    for _ in 0..6 {
        server.next_frame().await;
    }

    for (channel, index) in [("candle", 0), ("l2Book", 0), ("trades", 0), ("allMids", 0)] {
        server.send(0, &fixture(channel, index));
    }

    let candle = timeout(WAIT, btc_minute.recv()).await.unwrap().unwrap();
    assert_eq!(
        (candle.coin.as_str(), candle.interval.as_str()),
        ("BTC", "1m")
    );
    let trades = timeout(WAIT, btc_trades.recv()).await.unwrap().unwrap();
    assert!(trades.iter().all(|trade| trade.coin == "BTC") && !trades.is_empty());
    let all_mids = timeout(WAIT, mids.recv()).await.unwrap().unwrap();
    assert!(all_mids.mids.contains_key("BTC"));

    assert_eq!(btc_hour.try_recv(), None);
    assert_eq!(eth_book.try_recv(), None);
    assert_eq!(dex_mids.try_recv(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn context_frames_reach_their_feeds() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let mut btc = client.active_asset_ctx("BTC");
    let mut eth = client.active_asset_ctx("ETH");
    let mut hype = client.active_spot_asset_ctx("@107");
    let mut dexs = client.all_dexs_asset_ctxs();
    let mut spot = client.spot_asset_ctxs();
    let mut bbo = client.bbo("BTC");
    let mut wire = Vec::new();
    for _ in 0..6 {
        wire.push(server.next_frame().await.1["subscription"].clone());
    }
    assert!(wire.contains(&json!({ "type": "activeAssetCtx", "coin": "@107" })));

    for channel in [
        "activeAssetCtx",
        "activeSpotAssetCtx",
        "allDexsAssetCtxs",
        "spotAssetCtxs",
        "bbo",
    ] {
        server.send(0, &fixture(channel, 0));
    }

    let btc = timeout(WAIT, btc.recv()).await.unwrap().unwrap();
    assert_eq!(btc.coin, "BTC");
    assert!(!btc.ctx.mark_px.is_empty());
    let hype = timeout(WAIT, hype.recv()).await.unwrap().unwrap();
    assert_eq!(hype.coin, "@107");
    let dexs = timeout(WAIT, dexs.recv()).await.unwrap().unwrap();
    assert_eq!(dexs.ctxs[0].0, "", "the main dex comes first");
    let spot = timeout(WAIT, spot.recv()).await.unwrap().unwrap();
    assert_eq!(spot[0].coin, "PURR/USDC");
    let bbo = timeout(WAIT, bbo.recv()).await.unwrap().unwrap();
    assert!(bbo.bbo.iter().all(Option::is_some));
    assert_eq!(eth.try_recv(), None);
}

/// `activeAssetData` is keyed by user and coin; a frame for another coin or user is not ours.
#[tokio::test(flavor = "multi_thread")]
async fn active_asset_data_reaches_only_its_user_and_coin() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let user = "0x00000000000000000000000000000000000000AA";
    let mut btc = client.active_asset_data(user, "BTC");
    let mut eth = client.active_asset_data(user, "ETH");
    let mut wire = Vec::new();
    for _ in 0..2 {
        wire.push(server.next_frame().await.1["subscription"].clone());
    }
    assert!(wire.contains(&json!({
        "type": "activeAssetData",
        "user": "0x00000000000000000000000000000000000000aa",
        "coin": "BTC"
    })));
    let frame = |user: &str, coin: &str| {
        json!({"channel": "activeAssetData", "data": {
            "user": user, "coin": coin, "leverage": {"type": "cross", "value": 20},
            "maxTradeSzs": ["0.5", "0.4"], "availableToTrade": ["286.1", "285.9"], "markPx": "90000.0"
        }})
        .to_string()
    };
    server.send(
        0,
        &frame("0x00000000000000000000000000000000000000bb", "BTC"),
    );
    server.send(
        0,
        &frame("0x00000000000000000000000000000000000000aa", "BTC"),
    );
    let UserData::ActiveAssetData(data) = timeout(WAIT, btc.recv()).await.unwrap().unwrap() else {
        panic!("not activeAssetData")
    };
    assert_eq!(data.user, "0x00000000000000000000000000000000000000aa");
    assert_eq!(
        data.available_to_trade,
        ["286.1".to_owned(), "285.9".to_owned()]
    );
    assert_eq!(eth.try_recv(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn pings_on_an_idle_connection_and_reconnects_when_no_pong_comes_back() {
    let mut server = FakeServer::start().await;
    let config = WsConfig {
        ping_interval: Duration::from_millis(200),
        pong_timeout: Duration::from_millis(200),
        ..server.config()
    };
    let client = WsClient::with_config(&Handle::current(), config);
    let mut state = client.watch_state();
    let _book = client.l2_book("BTC", None, None);
    assert_eq!(server.next_frame().await, (0, subscribe(btc_book())));

    assert_eq!(server.next_frame().await, (0, json!({ "method": "ping" })));
    assert_eq!(
        server.next_frame().await,
        (0, json!({ "method": "ping" })),
        "pong answered, connection kept"
    );
    assert_eq!(client.state(), ConnectionState::Open);

    server.answer_pings.store(false, Ordering::SeqCst);
    wait_for_state(&mut state, |s| matches!(s, ConnectionState::Backoff { .. })).await;
    let reconnected = loop {
        let (connection, frame) = server.next_frame().await;
        if connection == 1 {
            break frame;
        }
    };
    assert_eq!(reconnected, subscribe(btc_book()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feed_that_goes_quiet_turns_stale_and_forces_a_reconnect() {
    let mut server = FakeServer::start().await;
    let config = WsConfig {
        stale_check_interval: Duration::from_millis(50),
        stale_threshold: |_| Some(Duration::from_millis(300)),
        ..server.config()
    };
    let client = WsClient::with_config(&Handle::current(), config);
    let mut book = client.l2_book("BTC", None, None);
    let mut stale = book.watch_stale();
    assert_eq!(server.next_frame().await, (0, subscribe(btc_book())));
    assert_eq!(
        server.frames_within(Duration::from_millis(500)).await,
        [],
        "no data yet, so never stale"
    );
    assert!(!book.is_stale());

    server.send(0, &fixture("l2Book", 0));
    timeout(WAIT, book.recv()).await.unwrap().unwrap();
    wait_for_stale(&mut stale, true).await;
    assert_eq!(server.next_frame().await, (1, subscribe(btc_book())));
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_frames_are_dropped() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let mut book = client.l2_book("BTC", None, None);
    server.next_frame().await;

    let mut huge: Value = serde_json::from_str(&fixture("l2Book", 0)).unwrap();
    huge["data"]["spread"] = Value::String("9".repeat(1024 * 1024));
    server.send(0, &huge.to_string());
    server.send(0, &fixture("l2Book", 1));

    assert_eq!(
        timeout(WAIT, book.recv()).await.unwrap(),
        Some(recorded_book(1))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_on_request_resubscribes() {
    let mut server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let _book = client.l2_book("BTC", None, None);
    assert_eq!(server.next_frame().await, (0, subscribe(btc_book())));
    client.reconnect();
    assert_eq!(server.next_frame().await, (1, subscribe(btc_book())));
}

#[test]
fn works_from_a_thread_outside_the_runtime() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut server = runtime.block_on(FakeServer::start());
    let client = WsClient::with_config(runtime.handle(), server.config());
    let mut book = client.l2_book("BTC", None, None);
    runtime.block_on(server.next_frame());
    server.send(0, &fixture("l2Book", 2));

    let received = std::thread::spawn(move || book.blocking_recv())
        .join()
        .unwrap();
    assert_eq!(received, Some(recorded_book(2)));
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_new_subscriptions_past_the_tracked_key_limit() {
    let server = FakeServer::start().await;
    let client = WsClient::with_config(&Handle::current(), server.config());
    let limit = ht_hl::ws::policy::MAX_TRACKED_KEYS;
    let mut feeds: Vec<_> = (0..limit)
        .map(|i| client.trades(&format!("COIN{i}")))
        .collect();
    let mut refused = client.trades("ONE-TOO-MANY");
    let mut duplicate = client.trades("COIN0");

    assert_eq!(timeout(WAIT, refused.recv()).await.unwrap(), None);
    assert_eq!(duplicate.try_recv(), None);
    wait_for_state(&mut client.watch_state(), |s| *s == ConnectionState::Open).await;
    server.send(0, &fixture("trades", 0).replace("\"BTC\"", "\"COIN0\""));
    assert!(
        timeout(WAIT, duplicate.recv()).await.unwrap().is_some(),
        "a live key still accepts new feeds"
    );
    assert!(timeout(WAIT, feeds[0].recv()).await.unwrap().is_some());
}
