//! The window's root: one network's data layer and the shell over it. Switching network builds a
//! fresh session (clients, markets, account, trading, feeds, shell) the way launch does, then drops the
//! old one, whose streams end with it. The web reloads the page instead.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use ht_hl::Network;
use ht_hl::ws::ConnectionState;
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;

use super::{OpenSettings, Preferences, RunningNetwork};
use crate::account::keystore::SecretStore;
use crate::account::{Account, AgentCheck, InfoAgentCheck};
use crate::chart::CandleSource;
use crate::hl::{Connection, Hyperliquid};
use crate::markets::{Markets, MarketsUpdate};
use crate::shell::Shell;
use crate::store::{SelectedMarket, Store};
use crate::trade::{Exchange, HlExchange, Trading, TradingGlobal, random_plan_id};

/// What a network hands the session.
pub struct Parts {
    pub markets: UnboundedReceiver<MarketsUpdate>,
    pub connection: watch::Receiver<ConnectionState>,
    pub check: Arc<dyn AgentCheck>,
    /// The account's one exchange client, on this network.
    pub exchange: Arc<dyn Exchange>,
}

/// Starts one network's clients. The real one also installs the globals panels read their
/// feeds from; tests hand back channels.
pub trait Backend: 'static {
    fn start(&self, network: Network, cx: &mut App) -> Parts;
}

/// Hyperliquid, on one network thread for the whole run.
pub struct HlBackend {
    runtime: Handle,
}

impl HlBackend {
    pub fn spawn() -> Self {
        Self {
            runtime: Hyperliquid::spawn_runtime(),
        }
    }
}

impl Backend for HlBackend {
    fn start(&self, network: Network, cx: &mut App) -> Parts {
        let hyperliquid = Hyperliquid::on(&self.runtime, network);
        let parts = Parts {
            markets: hyperliquid.market_updates(),
            connection: hyperliquid.ws.watch_state(),
            check: Arc::new(InfoAgentCheck {
                runtime: hyperliquid.runtime.clone(),
                info: hyperliquid.info.clone(),
            }),
            exchange: Arc::new(HlExchange::new(self.runtime.clone(), network)),
        };
        cx.set_global(CandleSource::for_app(&hyperliquid));
        // Replacing the last network's clients drops its websocket once its panels let go.
        cx.set_global(hyperliquid);
        parts
    }
}

pub struct Workspace {
    backend: Rc<dyn Backend>,
    store: Store,
    keys: Arc<dyn SecretStore>,
    network: Network,
    shell: Entity<Shell>,
    _preferences: Subscription,
}

impl Workspace {
    /// On the saved network. `preferences` must be the installed ones.
    pub fn new(
        backend: Rc<dyn Backend>,
        store: Store,
        keys: Arc<dyn SecretStore>,
        preferences: &Entity<Preferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let network = preferences.read(cx).settings().network();
        let shell = start(&*backend, network, &store, &keys, window, cx);
        let observe = cx.observe_in(preferences, window, |this, preferences, window, cx| {
            let network = preferences.read(cx).settings().network();
            if network != this.network {
                this.switch(network, window, cx);
            }
        });
        Self {
            backend,
            store,
            keys,
            network,
            shell,
            _preferences: observe,
        }
    }

    fn switch(&mut self, network: Network, window: &mut Window, cx: &mut Context<Self>) {
        window.close_all_dialogs(cx);
        self.network = network;
        self.shell = start(&*self.backend, network, &self.store, &self.keys, window, cx);
        cx.notify();
    }
}

/// Everything that belongs to one network. The account is that network's saved one, or none.
/// Trading is new too: its exchange client signs only for this network, and a mainnet "yes, real
/// funds" never outlives the session that asked for it.
fn start(
    backend: &dyn Backend,
    network: Network,
    store: &Store,
    keys: &Arc<dyn SecretStore>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Shell> {
    let parts = backend.start(network, cx);
    cx.set_global(RunningNetwork(network));
    let markets = cx.new(|cx| Markets::new(parts.markets, cx));
    let connection = cx.new(|cx| Connection::new(parts.connection, cx));
    let account = cx.new(|cx| {
        Account::new(
            network,
            store.clone(),
            keys.clone(),
            parts.check,
            parts.exchange,
            cx,
        )
    });
    Account::install(account.clone(), cx);
    let trading = cx.new(|_| Trading::new(account, Arc::new(random_plan_id)));
    cx.set_global(TradingGlobal(trading));
    let selected = cx.new(|_| SelectedMarket::new(store.clone()));
    cx.new(|cx| Shell::new(markets, selected, connection, window, cx))
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_action(|_: &OpenSettings, window, cx| super::open(window, cx))
            .child(self.shell.clone())
    }
}
