//! Every write the app sends to Hyperliquid goes through [`Trading::submit`]: the order ticket,
//! position closes, cancels, leverage and position TP/SL. One path checks the action as the SDK
//! would, asks once per session before anything touches mainnet, signs with the account's agent
//! key, posts it with the account's one exchange client, and turns the reply into a toast the way
//! the web's `use-submit-plan.ts` and `order-toast.tsx` do.

pub mod actions;
mod overlay;
pub mod panel;
pub mod ticket;

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Global};
use ht_core::order_plan::{ActionError, PlanId, PlanLeg, validate_l1_action};
use ht_core::order_result::{
    OrderOutcome, OrderResult, interpret_order_reply, interpret_twap_reply,
};
use ht_core::signing::{Address, BuilderFee, L1Action, PrivateKey};
use ht_hl::Network;
use ht_hl::exchange::{
    CancelStatus, ExchangeClient, ExchangeError, ExchangeResponse, MainnetOptIn, OrderStatus,
};
use serde_json::json;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

pub use overlay::TradeOverlay;
#[cfg(test)]
pub use overlay::toast_label;

use crate::account::{Account, AccountGlobal};
use crate::user::AccountData;

/// `ORDER_TOAST_SUCCESS_DURATION_MS`: a success toast leaves on its own after this long.
const SUCCESS_TOAST: Duration = Duration::from_secs(5);

pub type Reply = Result<ExchangeResponse, ExchangeError>;

/// Signs and posts one L1 action. The real one wraps the account's single [`ExchangeClient`];
/// tests record what would have been sent.
pub trait Exchange: 'static {
    fn send(
        &self,
        key: PrivateKey,
        action: L1Action,
        mainnet: Option<MainnetOptIn>,
    ) -> oneshot::Receiver<Reply>;
}

/// The account's exchange client on the network thread. Every send clones the one client, so
/// every clone shares its nonce source; a mainnet send clones it with the session's opt-in.
pub struct HlExchange {
    runtime: Handle,
    client: ExchangeClient,
}

impl HlExchange {
    pub fn new(runtime: Handle, network: Network) -> Self {
        Self {
            runtime,
            client: ExchangeClient::new(network),
        }
    }
}

impl Exchange for HlExchange {
    fn send(
        &self,
        key: PrivateKey,
        action: L1Action,
        mainnet: Option<MainnetOptIn>,
    ) -> oneshot::Receiver<Reply> {
        let (tx, rx) = oneshot::channel();
        let client = match mainnet {
            Some(opt_in) => self.client.clone().allow_mainnet(opt_in),
            None => self.client.clone(),
        };
        self.runtime.spawn(async move {
            tx.send(client.send_l1(&key, &action).await).ok();
        });
        rx
    }
}

/// Exchange error text in plain words. Hyperliquid's agent cap is the one users hit and cannot
/// read: a fourth named API wallet is refused with "Too many extra agents".
pub fn plain_error(message: &str) -> String {
    if message.contains("Too many extra agents") {
        return "Hyperliquid allows only a few named API wallets per account, and this one has \
                them all. Remove an API wallet you no longer use (Hyperliquid's API page lists \
                them), then try again."
            .into();
    }
    message.to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueOrderType {
    Market,
    Limit,
    Trigger,
    Scale,
    Twap,
}

impl QueueOrderType {
    /// `getOrderTypeLabel` in `order-toast.tsx`.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::Trigger => Some("Trigger"),
            Self::Scale => Some("Scale"),
            Self::Twap => Some("TWAP"),
            Self::Market | Self::Limit => None,
        }
    }
}

/// What an order toast shows before the reply: `OrderQueueItem` without its status.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderLabel {
    pub market: String,
    pub is_buy: bool,
    pub size: String,
    pub price: Option<String>,
    pub order_type: QueueOrderType,
    pub tp_price: Option<String>,
    pub sl_price: Option<String>,
}

/// How a reply is read and shown, per kind of write.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// The order ticket: a queue toast that turns into the result. `plan` names the submission,
    /// `legs` and `sizes` each order of it.
    Ticket {
        plan: PlanId,
        label: OrderLabel,
        legs: Vec<PlanLeg>,
        sizes: Vec<String>,
    },
    Twap {
        plan: PlanId,
        label: OrderLabel,
    },
    /// A position row's market close, reverse, limit close or TP/SL: a toast with `title` on
    /// success (none for TP/SL, as on the web), the error (or `failure`) otherwise. A close or
    /// reverse that filled only in part shows `partial` with the fill, and stays until dismissed:
    /// the web says "closed" whatever filled.
    Row {
        asset: u64,
        /// The position it was built for, when a dialog built it.
        held: Option<Held>,
        title: Option<String>,
        partial: Option<String>,
        description: Option<String>,
        failure: String,
        legs: Vec<PlanLeg>,
        sizes: Vec<String>,
    },
    Cancel {
        oids: Vec<u64>,
    },
    /// A TWAP's cancel: no toast when it works, the error when it does not.
    TwapCancel,
    Leverage {
        asset: u64,
    },
}

/// What an order action carries besides its orders: the plan id its cloids come from, and the
/// builder fee the account approved, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct Stamp {
    pub plan_id: PlanId,
    pub builder: Option<BuilderFee>,
}

impl Submission {
    /// A row write bound to the position it was built for.
    pub fn held(mut self, position: Held) -> Self {
        if let Reading::Row { held, .. } = &mut self.reading {
            *held = Some(position);
        }
        self
    }
}

/// The position a row write was built for. A write that waits for the mainnet yes is sent only
/// while the account still holds exactly this position.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub data: Entity<AccountData>,
    pub account: Address,
    pub coin: String,
    pub is_long: bool,
    /// `|szi|`.
    pub size: String,
}

impl Held {
    fn holds(&self, cx: &App) -> bool {
        let data = self.data.read(cx);
        if data.connected_address() != Some(self.account) {
            return false;
        }
        let size = ht_core::big::Big::parse(&self.size).ok();
        data.positions()
            .unwrap_or_default()
            .into_iter()
            .find(|p| p.coin == self.coin)
            .is_some_and(|p| {
                let long = !p.szi.starts_with('-');
                long == self.is_long
                    && ht_core::big::Big::parse(p.szi.trim_start_matches('-')).ok() == size
            })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Submission {
    pub action: L1Action,
    pub reading: Reading,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToastBody {
    Order {
        label: OrderLabel,
        /// `None` while the request is in flight.
        result: Option<OrderResult>,
    },
    Message {
        success: bool,
        title: String,
        description: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub body: ToastBody,
    /// The connected account it reports on: it shows only while that account is connected.
    account: Option<Address>,
}

impl Toast {
    fn is_success(&self) -> bool {
        match &self.body {
            ToastBody::Order { result, .. } => matches!(result, Some(OrderResult::Placed { .. })),
            ToastBody::Message { success, .. } => *success,
        }
    }
}

/// What the ticket hears back about its own submissions.
#[derive(Debug, Clone, PartialEq)]
pub enum TradingEvent {
    /// The submission `plan` settled. `clear` is `shouldClearTicket`: placed, or sent with an
    /// unknown result.
    TicketSettled { plan: PlanId, clear: bool },
}

/// A write in flight, so a second press on the same thing does nothing.
#[derive(Debug, Clone, PartialEq)]
enum Busy {
    Ticket,
    Row(u64),
    Oid(u64),
    TwapCancel,
    Leverage(u64),
}

impl Reading {
    fn busy(&self) -> Vec<Busy> {
        match self {
            Reading::Ticket { .. } | Reading::Twap { .. } => vec![Busy::Ticket],
            Reading::Row { asset, .. } => vec![Busy::Row(*asset)],
            Reading::Cancel { oids } => oids.iter().map(|oid| Busy::Oid(*oid)).collect(),
            Reading::TwapCancel => vec![Busy::TwapCancel],
            Reading::Leverage { asset } => vec![Busy::Leverage(*asset)],
        }
    }
}

pub struct Trading {
    account: Entity<Account>,
    /// The user's "yes, real funds" for this session. Only [`Trading::confirm_mainnet`] makes it.
    mainnet: Option<MainnetOptIn>,
    /// A mainnet write waiting on that answer, with the account it was made for. Nothing is
    /// signed while it waits.
    awaiting: Option<(Submission, Option<Address>)>,
    busy: Vec<Busy>,
    toasts: Vec<Toast>,
    next_toast: u64,
    plan_ids: Arc<dyn Fn() -> PlanId>,
}

impl EventEmitter<TradingEvent> for Trading {}

/// The app's one trading entity, for views that cannot be handed it.
pub struct TradingGlobal(pub Entity<Trading>);

impl Global for TradingGlobal {}

/// `createPlanId`: 14 random bytes per plan.
pub fn random_plan_id() -> PlanId {
    let mut bytes = [0u8; ht_core::order_plan::PLAN_ID_BYTES];
    getrandom::fill(&mut bytes).expect("the OS has randomness");
    PlanId::from_bytes(bytes)
}

impl Trading {
    pub fn new(account: Entity<Account>, plan_ids: Arc<dyn Fn() -> PlanId>) -> Self {
        Self {
            account,
            mainnet: None,
            awaiting: None,
            busy: Vec::new(),
            toasts: Vec::new(),
            next_toast: 0,
            plan_ids,
        }
    }

    /// On the app's account, once one is installed.
    pub fn for_app(cx: &mut App) -> Option<Entity<Self>> {
        if let Some(global) = cx.try_global::<TradingGlobal>() {
            return Some(global.0.clone());
        }
        let account = cx.try_global::<AccountGlobal>()?.0.clone();
        let trading = cx.new(|_| Self::new(account, Arc::new(random_plan_id)));
        cx.set_global(TradingGlobal(trading.clone()));
        Some(trading)
    }

    pub fn account(&self) -> &Entity<Account> {
        &self.account
    }

    /// The builder fee the connected account's orders carry, if any.
    pub fn builder(&self, cx: &App) -> Option<BuilderFee> {
        self.account.read(cx).builder()
    }

    /// A fresh plan id and the account's builder fee, for the next order action.
    pub fn stamp(&self, cx: &App) -> Stamp {
        Stamp {
            plan_id: (self.plan_ids)(),
            builder: self.builder(cx),
        }
    }

    /// The toasts of the connected account: another account's results are not its own.
    pub fn toasts(&self, cx: &App) -> Vec<Toast> {
        let account = self.connected(cx);
        self.toasts
            .iter()
            .filter(|toast| toast.account == account)
            .cloned()
            .collect()
    }

    pub fn awaiting_mainnet(&self) -> Option<&Submission> {
        self.awaiting.as_ref().map(|(submission, _)| submission)
    }

    fn connected(&self, cx: &App) -> Option<Address> {
        match self.account.read(cx).state() {
            crate::account::AccountState::Connected(connected) => Some(connected.address),
            _ => None,
        }
    }

    pub fn is_submitting(&self) -> bool {
        self.busy.contains(&Busy::Ticket)
    }

    /// Assets with a close, reverse or TP/SL in flight.
    pub fn busy_assets(&self) -> Vec<u64> {
        self.busy
            .iter()
            .filter_map(|busy| match busy {
                Busy::Row(asset) => Some(*asset),
                _ => None,
            })
            .collect()
    }

    /// Orders with a cancel in flight.
    pub fn cancelling_oids(&self) -> Vec<u64> {
        self.busy
            .iter()
            .filter_map(|busy| match busy {
                Busy::Oid(oid) => Some(*oid),
                _ => None,
            })
            .collect()
    }

    /// The web's `twapCancel` mutation is pending: every TWAP's Cancel waits for it.
    pub fn is_cancelling_twap(&self) -> bool {
        self.busy.contains(&Busy::TwapCancel)
    }

    pub fn is_updating_leverage(&self, asset: u64) -> bool {
        self.busy.contains(&Busy::Leverage(asset))
    }

    /// Checks the action, then on mainnet waits for the user's confirmation before signing.
    pub fn submit(&mut self, submission: Submission, cx: &mut Context<Self>) {
        let busy = submission.reading.busy();
        if busy.iter().any(|b| self.busy.contains(b)) || self.awaiting.is_some() {
            return;
        }
        // The client checks again with the real nonce; this check only answers before the dialog.
        if let Err(error) = validate_l1_action(&submission.action, 0, None) {
            self.fail_before_send(&submission.reading, &error, cx);
            return;
        }
        if self.account.read(cx).network() == Network::Mainnet && self.mainnet.is_none() {
            self.awaiting = Some((submission, self.connected(cx)));
            cx.notify();
            return;
        }
        self.send(submission, cx);
    }

    /// The confirmation dialog's "send" button. The only place a [`MainnetOptIn`] is made.
    pub fn confirm_mainnet(&mut self, cx: &mut Context<Self>) {
        let Some((submission, account)) = self.awaiting.take() else {
            return;
        };
        // Made for an account that is no longer connected: it is not this one's to sign.
        if account != self.connected(cx) {
            cx.notify();
            return;
        }
        self.mainnet = Some(MainnetOptIn::user_confirmed());
        // A close, reverse or TP/SL built before the yes, for a position that has moved since.
        if let Reading::Row {
            held: Some(held), ..
        } = &submission.reading
            && !held.holds(cx)
        {
            let title = format!(
                "The {} position changed while you confirmed. Nothing was sent.",
                held.coin
            );
            let body = ToastBody::Message {
                success: false,
                title,
                description: None,
            };
            self.push(body, account);
            cx.notify();
            return;
        }
        self.send(submission, cx);
    }

    /// The dialog's cancel: the waiting write is dropped unsent.
    pub fn cancel_mainnet(&mut self, cx: &mut Context<Self>) {
        if self.awaiting.take().is_some() {
            cx.notify();
        }
    }

    /// The ticket's plan could not be built: `submitPlan` with plan errors.
    pub fn report_not_sent(
        &mut self,
        plan: PlanId,
        label: OrderLabel,
        error: String,
        cx: &mut Context<Self>,
    ) {
        let reading = Reading::Ticket {
            plan,
            label,
            legs: Vec::new(),
            sizes: Vec::new(),
        };
        let account = self.connected(cx);
        self.settle_toast(&reading, None, OrderResult::NotSent(error), account, cx);
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|toast| toast.id != id);
        cx.notify();
    }

    fn fail_before_send(&mut self, reading: &Reading, error: &ActionError, cx: &mut Context<Self>) {
        let message = format!("Not sent: {error}");
        let account = self.connected(cx);
        self.settle_toast(reading, None, OrderResult::NotSent(message), account, cx);
    }

    fn send(&mut self, submission: Submission, cx: &mut Context<Self>) {
        let Submission { action, reading } = submission;
        let signer = match self.account.read(cx).signer() {
            Ok(signer) => signer,
            Err(error) => {
                let account = self.connected(cx);
                self.settle_toast(&reading, None, OrderResult::NotSent(error), account, cx);
                return;
            }
        };
        // Its toasts report on the account that signed it, whoever is connected by the reply.
        let account = self.connected(cx);
        let toast = match &reading {
            Reading::Ticket { label, .. } | Reading::Twap { label, .. } => {
                let body = ToastBody::Order {
                    label: label.clone(),
                    result: None,
                };
                Some(self.push(body, account))
            }
            _ => None,
        };
        self.busy.extend(reading.busy());
        let reply = signer.send(action, self.mainnet);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let reply = reply.await.unwrap_or_else(|_| {
                Err(ExchangeError::Decode("the network thread stopped".into()))
            });
            this.update(cx, |trading, cx| {
                trading.settle(reading, toast, reply, account, cx)
            })
            .ok();
        })
        .detach();
    }

    fn settle(
        &mut self,
        reading: Reading,
        toast: Option<u64>,
        reply: Reply,
        account: Option<Address>,
        cx: &mut Context<Self>,
    ) {
        for busy in reading.busy() {
            if let Some(index) = self.busy.iter().position(|b| *b == busy) {
                self.busy.remove(index);
            }
        }
        let result = read_reply(&reading, reply);
        self.settle_toast(&reading, toast, result, account, cx);
    }

    fn settle_toast(
        &mut self,
        reading: &Reading,
        toast: Option<u64>,
        result: OrderResult,
        account: Option<Address>,
        cx: &mut Context<Self>,
    ) {
        let id = match reading {
            Reading::Ticket { plan, label, .. } | Reading::Twap { plan, label } => {
                let clear = matches!(result, OrderResult::Placed { .. } | OrderResult::Unknown(_));
                cx.emit(TradingEvent::TicketSettled { plan: *plan, clear });
                let body = ToastBody::Order {
                    label: match &result {
                        // `resultToQueueUpdate`: a sole fill shows its average price.
                        OrderResult::Placed {
                            avg_px: Some(avg_px),
                            ..
                        } => OrderLabel {
                            price: Some(avg_px.clone()),
                            ..label.clone()
                        },
                        _ => label.clone(),
                    },
                    result: Some(result),
                };
                match toast.and_then(|id| self.toasts.iter_mut().find(|t| t.id == id)) {
                    Some(existing) => {
                        existing.body = body;
                        existing.id
                    }
                    None => self.push(body, account),
                }
            }
            Reading::Row {
                title,
                partial,
                description,
                failure,
                ..
            } => self.push(
                match (result, title) {
                    (
                        OrderResult::Placed {
                            outcome: OrderOutcome::PartiallyFilled,
                            detail,
                            ..
                        },
                        _,
                    ) if partial.is_some() => ToastBody::Message {
                        success: false,
                        title: partial.clone().unwrap_or_default(),
                        description: detail,
                    },
                    (OrderResult::Placed { .. }, None) => {
                        cx.notify();
                        return;
                    }
                    (OrderResult::Placed { .. }, Some(title)) => ToastBody::Message {
                        success: true,
                        title: title.clone(),
                        description: description.clone(),
                    },
                    (failed, _) => ToastBody::Message {
                        success: false,
                        title: error_text(&failed)
                            .filter(|error| !error.is_empty())
                            .unwrap_or_else(|| failure.clone()),
                        description: None,
                    },
                },
                account,
            ),
            Reading::Cancel { .. } | Reading::TwapCancel | Reading::Leverage { .. } => match result
            {
                // The web shows nothing on a good cancel or leverage change: the row or the
                // header updates.
                OrderResult::Placed { .. } => {
                    cx.notify();
                    return;
                }
                failed => self.push(
                    ToastBody::Message {
                        success: false,
                        title: error_text(&failed).unwrap_or_default(),
                        description: None,
                    },
                    account,
                ),
            },
        };
        let succeeded = self.toasts.iter().any(|t| t.id == id && t.is_success());
        if succeeded {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SUCCESS_TOAST).await;
                this.update(cx, |trading, cx| trading.dismiss(id, cx)).ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn push(&mut self, body: ToastBody, account: Option<Address>) -> u64 {
        self.next_toast += 1;
        let id = self.next_toast;
        self.toasts.push(Toast { id, body, account });
        id
    }
}

fn error_text(result: &OrderResult) -> Option<String> {
    match result {
        OrderResult::Placed { .. } => None,
        OrderResult::Failed(error)
        | OrderResult::Canceled(error)
        | OrderResult::Unknown(error)
        | OrderResult::NotSent(error) => Some(error.clone()),
    }
}

/// The reply as the web's toast reads it, with the agent cap in plain words. A good cancel or
/// leverage change reads as placed.
pub fn read_reply(reading: &Reading, reply: Reply) -> OrderResult {
    match read_raw_reply(reading, reply) {
        OrderResult::Failed(error) => OrderResult::Failed(plain_error(&error)),
        other => other,
    }
}

fn read_raw_reply(reading: &Reading, reply: Reply) -> OrderResult {
    let response = match reply {
        Ok(response) => response,
        Err(ExchangeError::Rejected(message)) => return OrderResult::Failed(plain_error(&message)),
        Err(ExchangeError::Invalid(error)) => {
            return OrderResult::NotSent(format!("Not sent: {error}"));
        }
        Err(ExchangeError::MainnetRefused) => {
            return OrderResult::NotSent("Not sent: mainnet was not confirmed".into());
        }
        // The request may have reached the exchange. The web resends and looks it up; the
        // desktop does not resend, so it says what it knows.
        Err(
            error @ (ExchangeError::Transport(_)
            | ExchangeError::Status { .. }
            | ExchangeError::Decode(_)),
        ) => {
            return OrderResult::Unknown(format!(
                "No answer from the exchange ({error}). Check open orders before sending again."
            ));
        }
    };
    match (reading, response) {
        (
            Reading::Ticket { legs, sizes, .. } | Reading::Row { legs, sizes, .. },
            ExchangeResponse::Order(statuses),
        ) => {
            // An ambiguous reply must clear the submitted draft. Leaving it ready to
            // resubmit can duplicate a fill that already reached the exchange.
            if statuses.is_empty()
                || statuses.len() > legs.len()
                || statuses.iter().any(|status| {
                    matches!(status, OrderStatus::Filled { total_sz, .. }
                        if ht_core::big::Big::safe(total_sz) <= ht_core::big::Big::zero())
                })
            {
                return OrderResult::Unknown(
                    "Order not confirmed. Check open orders and fills before sending again.".into(),
                );
            }
            interpret_order_reply(
                &json!({ "type": "order", "data": { "statuses": statuses } }),
                legs,
                sizes,
            )
        }
        (Reading::Twap { .. }, ExchangeResponse::Other { kind, data }) if kind == "twapOrder" => {
            if !data["status"]["error"].is_string() && !data["status"]["running"]["twapId"].is_u64()
            {
                return OrderResult::Unknown("TWAP not confirmed. Check the TWAP tab.".into());
            }
            interpret_twap_reply(&json!({ "type": kind, "data": data }))
        }
        (Reading::Cancel { oids }, ExchangeResponse::Cancel(statuses)) => {
            if statuses.len() != oids.len() || statuses.is_empty() {
                return OrderResult::Unknown(
                    "Cancellation not confirmed for every order. Check open orders.".into(),
                );
            }
            let errors: Vec<String> = statuses
                .into_iter()
                .filter_map(|status| match status {
                    CancelStatus::Success => None,
                    CancelStatus::Error(error) => Some(plain_error(&error)),
                })
                .collect();
            if errors.is_empty() {
                placed()
            } else {
                OrderResult::Failed(errors.join("; "))
            }
        }
        (Reading::TwapCancel, ExchangeResponse::Other { kind, data }) if kind == "twapCancel" => {
            // `{"status":"success"}` or `{"status":{"error":"..."}}`.
            match data["status"]["error"].as_str() {
                Some(error) => OrderResult::Failed(plain_error(error)),
                None if data["status"] == "success" => placed(),
                None => {
                    OrderResult::Unknown("Cancellation not confirmed. Check the TWAP tab.".into())
                }
            }
        }
        (Reading::Leverage { .. }, ExchangeResponse::Default) => placed(),
        _ => OrderResult::Unknown(
            "Unexpected exchange reply. Check the account before trying again.".into(),
        ),
    }
}

fn placed() -> OrderResult {
    OrderResult::Placed {
        outcome: OrderOutcome::Resting,
        detail: None,
        avg_px: None,
    }
}

#[cfg(test)]
pub mod fake {
    //! An exchange that records what would have been signed and answers from a script.

    use std::collections::VecDeque;
    use std::sync::Mutex;

    use ht_core::signing::{Address, L1Action, PrivateKey};
    use ht_hl::exchange::MainnetOptIn;
    use tokio::sync::oneshot;

    use super::{Exchange, Reply};

    #[derive(Debug, Clone, PartialEq)]
    pub struct Sent {
        pub signer: Address,
        pub action: L1Action,
        pub mainnet: bool,
    }

    #[derive(Default)]
    pub struct FakeExchange {
        sent: Mutex<Vec<Sent>>,
        replies: Mutex<VecDeque<Reply>>,
        waiting: Mutex<VecDeque<oneshot::Sender<Reply>>>,
    }

    impl FakeExchange {
        /// The answer to the next send. With none queued, a send waits for [`Self::answer`].
        pub fn reply(&self, reply: Reply) {
            self.replies.lock().unwrap().push_back(reply);
        }

        /// Answers the oldest send still waiting.
        pub fn answer(&self, reply: Reply) {
            let tx = self
                .waiting
                .lock()
                .unwrap()
                .pop_front()
                .expect("a send waiting");
            tx.send(reply).ok();
        }

        pub fn sent(&self) -> Vec<Sent> {
            self.sent.lock().unwrap().clone()
        }
    }

    impl Exchange for FakeExchange {
        fn send(
            &self,
            key: PrivateKey,
            action: L1Action,
            mainnet: Option<MainnetOptIn>,
        ) -> oneshot::Receiver<Reply> {
            self.sent.lock().unwrap().push(Sent {
                signer: key.address(),
                action,
                mainnet: mainnet.is_some(),
            });
            let (tx, rx) = oneshot::channel();
            match self.replies.lock().unwrap().pop_front() {
                Some(reply) => {
                    tx.send(reply).ok();
                }
                None => self.waiting.lock().unwrap().push_back(tx),
            }
            rx
        }
    }
}
