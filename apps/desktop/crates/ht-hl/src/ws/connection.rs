//! The connection task. It alone owns the socket and the subscription registry.

use std::collections::HashMap;
use std::time::Instant;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{interval_at, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use super::policy::{self, Backoff, MAX_TRACKED_KEYS};
use super::types::{ServerFrame, WsData, parse_frame};
use super::{ConnectionState, Subscription, WsConfig};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Sink = SplitSink<Socket, Message>;

const PING: &str = r#"{"method":"ping"}"#;

pub(crate) struct FeedTx {
    pub id: u64,
    pub data: broadcast::Sender<WsData>,
    pub stale: watch::Sender<bool>,
}

pub(crate) enum Command {
    Add {
        key: String,
        subscription: Subscription,
        feed: FeedTx,
    },
    Release {
        key: String,
        id: u64,
    },
    Reconnect,
    Shutdown,
}

struct Entry {
    subscription: Subscription,
    feeds: Vec<FeedTx>,
    last_message: Option<Instant>,
    stale: bool,
}

impl Entry {
    fn set_stale(&mut self, stale: bool) {
        self.stale = stale;
        for feed in &self.feeds {
            feed.stale.send_replace(stale);
        }
    }
}

/// Why a connection, or the wait before the next one, ended.
#[derive(Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    Reconnect,
    Shutdown,
}

#[derive(Serialize)]
struct ClientFrame<'a> {
    method: &'static str,
    subscription: &'a Subscription,
}

async fn send_subscription(
    sink: &mut Sink,
    method: &'static str,
    subscription: &Subscription,
) -> Flow {
    let text = serde_json::to_string(&ClientFrame {
        method,
        subscription,
    })
    .expect("frame serializes");
    match sink.send(Message::text(text)).await {
        Ok(()) => Flow::Continue,
        Err(_) => Flow::Reconnect,
    }
}

pub(crate) struct Connection {
    config: WsConfig,
    commands: mpsc::UnboundedReceiver<Command>,
    state: watch::Sender<ConnectionState>,
    entries: HashMap<String, Entry>,
    backoff: Backoff,
}

impl Connection {
    pub fn new(
        config: WsConfig,
        commands: mpsc::UnboundedReceiver<Command>,
        state: watch::Sender<ConnectionState>,
    ) -> Self {
        let backoff = Backoff::new(config.reconnect);
        Self {
            config,
            commands,
            state,
            entries: HashMap::new(),
            backoff,
        }
    }

    pub async fn run(mut self) {
        loop {
            self.state.send_replace(ConnectionState::Connecting);
            let flow = match self.connect().await {
                Ok(socket) => self.run_open(socket).await,
                Err(flow) => flow,
            };
            if flow == Flow::Shutdown {
                return;
            }
            for entry in self.entries.values_mut().filter(|entry| !entry.stale) {
                entry.set_stale(true);
            }
            let next = self.backoff.fail(Instant::now(), fastrand::f64());
            self.state.send_replace(next);
            let (ConnectionState::Backoff { until, .. } | ConnectionState::Cooldown { until }) =
                next
            else {
                unreachable!("backoff yields a waiting state")
            };
            if self.wait_until(until).await == Flow::Shutdown {
                return;
            }
        }
    }

    async fn connect(&mut self) -> Result<Socket, Flow> {
        let connecting = timeout(
            self.config.connect_timeout,
            tokio_tungstenite::connect_async(self.config.url.clone()),
        );
        tokio::pin!(connecting);
        loop {
            tokio::select! {
                result = &mut connecting => {
                    return match result {
                        Ok(Ok((socket, _))) => Ok(socket),
                        _ => Err(Flow::Reconnect),
                    };
                }
                command = self.commands.recv() => {
                    if self.handle(command, None).await == Flow::Shutdown {
                        return Err(Flow::Shutdown);
                    }
                }
            }
        }
    }

    async fn wait_until(&mut self, until: Instant) -> Flow {
        let wake = sleep_until(until.into());
        tokio::pin!(wake);
        loop {
            tokio::select! {
                _ = &mut wake => return Flow::Continue,
                command = self.commands.recv() => match self.handle(command, None).await {
                    Flow::Continue => {}
                    Flow::Reconnect => return Flow::Continue,
                    Flow::Shutdown => return Flow::Shutdown,
                },
            }
        }
    }

    async fn run_open(&mut self, socket: Socket) -> Flow {
        let (mut sink, mut stream): (Sink, SplitStream<Socket>) = socket.split();
        for entry in self.entries.values() {
            if send_subscription(&mut sink, "subscribe", &entry.subscription).await
                != Flow::Continue
            {
                return Flow::Reconnect;
            }
        }
        self.state.send_replace(ConnectionState::Open);

        let start = tokio::time::Instant::now();
        let mut ping = interval_at(start + self.config.ping_interval, self.config.ping_interval);
        let mut stale_check = interval_at(
            start + self.config.stale_check_interval,
            self.config.stale_check_interval,
        );
        let mut pong_deadline: Option<tokio::time::Instant> = None;
        loop {
            tokio::select! {
                command = self.commands.recv() => match self.handle(command, Some(&mut sink)).await {
                    Flow::Continue => {}
                    flow => return flow,
                },
                message = stream.next() => match message {
                    Some(Ok(Message::Text(text))) => {
                        self.backoff.reset();
                        match parse_frame(&text) {
                            Ok(ServerFrame::Pong) => pong_deadline = None,
                            Ok(ServerFrame::Data(data)) => {
                                if text.len() <= policy::payload_limit_bytes(data.channel()) {
                                    self.route(data);
                                }
                            }
                            Ok(_) | Err(_) => {}
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Flow::Reconnect,
                    Some(Ok(_)) => {}
                },
                _ = ping.tick() => {
                    if sink.send(Message::text(PING)).await.is_err() {
                        return Flow::Reconnect;
                    }
                    pong_deadline.get_or_insert(tokio::time::Instant::now() + self.config.pong_timeout);
                }
                _ = sleep_until(pong_deadline.unwrap_or(start)), if pong_deadline.is_some() => return Flow::Reconnect,
                _ = stale_check.tick() => {
                    if self.mark_newly_stale(Instant::now()) {
                        return Flow::Reconnect;
                    }
                }
            }
        }
    }

    /// Applies a caller command. Frames go out only while a socket is open; the next open re-sends every entry.
    async fn handle(&mut self, command: Option<Command>, sink: Option<&mut Sink>) -> Flow {
        match command {
            Some(Command::Add {
                key,
                subscription,
                feed,
            }) => {
                if let Some(entry) = self.entries.get_mut(&key) {
                    feed.stale.send_replace(entry.stale);
                    entry.feeds.push(feed);
                    return Flow::Continue;
                }
                if self.entries.len() >= MAX_TRACKED_KEYS {
                    return Flow::Continue;
                }
                let flow = match sink {
                    Some(sink) => send_subscription(sink, "subscribe", &subscription).await,
                    None => Flow::Continue,
                };
                let entry = Entry {
                    subscription,
                    feeds: vec![feed],
                    last_message: None,
                    stale: false,
                };
                self.entries.insert(key, entry);
                flow
            }
            Some(Command::Release { key, id }) => {
                let Some(entry) = self.entries.get_mut(&key) else {
                    return Flow::Continue;
                };
                entry.feeds.retain(|feed| feed.id != id);
                if !entry.feeds.is_empty() {
                    return Flow::Continue;
                }
                let entry = self.entries.remove(&key).expect("entry exists");
                match sink {
                    Some(sink) => send_subscription(sink, "unsubscribe", &entry.subscription).await,
                    None => Flow::Continue,
                }
            }
            Some(Command::Reconnect) => Flow::Reconnect,
            Some(Command::Shutdown) | None => Flow::Shutdown,
        }
    }

    fn route(&mut self, data: WsData) {
        let now = Instant::now();
        for entry in self
            .entries
            .values_mut()
            .filter(|entry| entry.subscription.matches(&data))
        {
            entry.last_message = Some(now);
            if entry.stale {
                entry.set_stale(false);
            }
            for feed in &entry.feeds {
                feed.data.send(data.clone()).ok();
            }
        }
    }

    /// Marks entries that just went stale. Any such entry means the socket is suspect.
    fn mark_newly_stale(&mut self, now: Instant) -> bool {
        let mut any = false;
        for entry in self.entries.values_mut().filter(|entry| !entry.stale) {
            let threshold = (self.config.stale_threshold)(entry.subscription.method());
            if policy::is_stale(entry.last_message, threshold, now) {
                entry.set_stale(true);
                any = true;
            }
        }
        any
    }
}
