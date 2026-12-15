//! The trading account. The main wallet never signs here: the user brings an agent key the
//! account already approved, either as the web app's device link or as a Hyperliquid API wallet.
//! The app checks the approval on the network, keeps the key in the Keychain, and remembers
//! which account and network it belongs to in `settings.json`.

mod connect;
pub mod keystore;

use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::{App, Context, Entity, Global, Task};
use ht_core::link::{LinkRead, read_link};
use ht_core::order_plan::default_builder;
use ht_core::signing::{Address, BuilderFee, Chain, PrivateKey};
use ht_hl::Network;
use ht_hl::agents::{AgentGrant, agent_grant, max_builder_fee};
use ht_hl::info::InfoClient;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

pub use connect::{AccountButton, open_connect_dialog};
use keystore::SecretStore;

use crate::store::{SavedAccount, Store};
use crate::trade::{Exchange, Reply};

/// Asks Hyperliquid whether `agent` may trade `account`.
pub trait AgentCheck: 'static {
    fn check(&self, account: Address, agent: Address) -> oneshot::Receiver<CheckResult>;
}

/// What Hyperliquid holds for an account and its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub grant: AgentGrant,
    /// The most the app's builder may charge the account, in tenths of a basis point; `None`
    /// when Hyperliquid did not say.
    pub max_builder_fee: Option<u32>,
}

pub type CheckResult = Result<Option<Approval>, String>;

/// The real check: `extraAgents`, then `userRole`, then `maxBuilderFee` for the app's builder,
/// on the network thread.
pub struct InfoAgentCheck {
    pub runtime: Handle,
    pub info: InfoClient,
}

impl AgentCheck for InfoAgentCheck {
    fn check(&self, account: Address, agent: Address) -> oneshot::Receiver<CheckResult> {
        let (tx, rx) = oneshot::channel();
        let info = self.info.clone();
        self.runtime.spawn(async move {
            let result = match agent_grant(&info, account, agent).await {
                Ok(Some(grant)) => {
                    // A failed read leaves the fee unknown, which sends orders without it: it
                    // must never stop the account from trading.
                    let max_builder_fee =
                        max_builder_fee(&info, account, default_builder().builder)
                            .await
                            .inspect_err(|error| eprintln!("account: maxBuilderFee: {error}"))
                            .ok();
                    Ok(Some(Approval {
                        grant,
                        max_builder_fee,
                    }))
                }
                Ok(None) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            tx.send(result).ok();
        });
        rx
    }
}

/// What the user pasted. Both forms carry a secret, so both wipe on drop.
pub enum Credentials {
    /// The web's device link, or just its fragment.
    Link(Zeroizing<String>),
    /// An API wallet from Hyperliquid's API page, and the account that approved it.
    ApiWallet {
        address: String,
        key: Zeroizing<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    InvalidLink,
    LinkExpired {
        valid_until: u64,
    },
    WrongNetwork {
        link: Network,
        app: Network,
    },
    InvalidAddress,
    InvalidKey,
    /// The pasted key is the account's own: the main wallet must never sign here.
    MainWalletKey,
    NotApproved,
    AgentExpired {
        valid_until: u64,
    },
    Check(String),
    Keystore(String),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLink => {
                f.write_str("That is not a HypeTerminal link. Copy the whole link again.")
            }
            Self::LinkExpired { valid_until } => write!(
                f,
                "This link expired on {}. Make a new one on the web.",
                date(*valid_until)
            ),
            Self::WrongNetwork { link, app } => write!(
                f,
                "This link is for {}, but the app is on {}.",
                network_label(*link),
                network_label(*app)
            ),
            Self::InvalidAddress => f.write_str("Enter the account address: 0x and 40 hex digits."),
            Self::InvalidKey => {
                f.write_str("Enter the API wallet's private key: 0x and 64 hex digits.")
            }
            Self::MainWalletKey => f.write_str(
                "That is the account's own key. Paste an API wallet key, never the main wallet's.",
            ),
            Self::NotApproved => {
                f.write_str("Hyperliquid has no approval for this key on this account.")
            }
            Self::AgentExpired { valid_until } => {
                write!(f, "This key's approval expired on {}.", date(*valid_until))
            }
            Self::Check(message) => write!(
                f,
                "Could not check with Hyperliquid: {}",
                crate::trade::plain_error(message)
            ),
            Self::Keystore(message) => write!(f, "Could not save the key: {message}"),
        }
    }
}

/// A verified agent. Its key is only in the keystore, not held here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connected {
    pub address: Address,
    pub agent_address: Address,
    pub agent_name: Option<String>,
    pub valid_until: Option<u64>,
    pub network: Network,
    pub max_builder_fee: Option<u32>,
}

#[derive(Debug)]
pub enum AccountState {
    Disconnected,
    Checking,
    Connected(Connected),
    Failed(ConnectError),
}

/// Parsed credentials, not yet checked on the network.
struct Pending {
    address: Address,
    key: PrivateKey,
}

pub struct Account {
    state: AccountState,
    network: Network,
    store: Store,
    keystore: Arc<dyn SecretStore>,
    check: Arc<dyn AgentCheck>,
    /// The account's one exchange client, so every write shares its nonce source.
    exchange: Arc<dyn Exchange>,
    _check: Option<Task<()>>,
}

/// The connected account's agent key, loaded for one write, and the client that sends it.
pub struct Signer {
    key: PrivateKey,
    exchange: Arc<dyn Exchange>,
}

impl Signer {
    pub fn send(
        self,
        action: ht_core::signing::L1Action,
        mainnet: Option<ht_hl::exchange::MainnetOptIn>,
    ) -> oneshot::Receiver<Reply> {
        self.exchange.send(self.key, action, mainnet)
    }
}

/// The app's one account, for views that cannot be handed it (the shell's header).
pub struct AccountGlobal(pub Entity<Account>);

impl Global for AccountGlobal {}

impl Account {
    /// Reconnects the saved account, if its key is still in the store.
    pub fn new(
        network: Network,
        store: Store,
        keystore: Arc<dyn SecretStore>,
        check: Arc<dyn AgentCheck>,
        exchange: Arc<dyn Exchange>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut account = Self {
            state: AccountState::Disconnected,
            network,
            store,
            keystore,
            check,
            exchange,
            _check: None,
        };
        if let Some(pending) = account.saved() {
            account.verify(pending, true, cx);
        }
        account
    }

    pub fn install(account: Entity<Account>, cx: &mut App) {
        cx.set_global(AccountGlobal(account));
    }

    pub fn state(&self) -> &AccountState {
        &self.state
    }

    pub fn network(&self) -> Network {
        self.network
    }

    /// The builder fee orders carry: the web's, once the account approved at least that much.
    /// The web asks the main wallet to approve it before its first order; an agent cannot, so
    /// without the approval the desktop sends orders with no builder instead of having them
    /// refused.
    pub fn builder(&self) -> Option<BuilderFee> {
        let AccountState::Connected(connected) = &self.state else {
            return None;
        };
        let builder = default_builder();
        (connected.max_builder_fee? >= builder.fee).then_some(builder)
    }

    /// The agent key of the connected account, read from the keystore for one write. The key
    /// stays in the keystore between writes.
    pub fn signer(&self) -> Result<Signer, String> {
        let AccountState::Connected(connected) = &self.state else {
            return Err("Connect a trading account first.".into());
        };
        let hex = self
            .keystore
            .load(&entry(self.network, &connected.address))
            .map_err(|error| format!("Could not read the agent key: {error}"))?
            .ok_or_else(|| "The agent key is missing. Connect the account again.".to_owned())?;
        let key = PrivateKey::from_hex(&hex)
            .map_err(|_| "The saved agent key is damaged. Connect the account again.".to_owned())?;
        if key.address() != connected.agent_address {
            return Err("The saved agent key does not match. Connect the account again.".into());
        }
        Ok(Signer {
            key,
            exchange: self.exchange.clone(),
        })
    }

    pub fn connect(&mut self, credentials: Credentials, cx: &mut Context<Self>) {
        if matches!(self.state, AccountState::Checking) {
            return;
        }
        match parse(&credentials, self.network, now_ms()) {
            Ok(pending) => self.verify(pending, false, cx),
            Err(error) => {
                self.state = AccountState::Failed(error);
                cx.notify();
            }
        }
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        self._check = None;
        self.forget();
        self.state = AccountState::Disconnected;
        cx.notify();
    }

    /// A stale error is not shown again when the dialog reopens.
    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, AccountState::Failed(_)) {
            self.state = AccountState::Disconnected;
            cx.notify();
        }
    }

    fn saved(&self) -> Option<Pending> {
        let saved = self.store.load().account?;
        if saved.network != network_name(self.network) {
            return None;
        }
        let address = Address::parse(&saved.address).ok()?;
        let hex = self
            .keystore
            .load(&entry(self.network, &address))
            .inspect_err(|error| eprintln!("account: {error}"))
            .ok()??;
        let key = PrivateKey::from_hex(&hex).ok()?;
        Some(Pending { address, key })
    }

    fn verify(&mut self, pending: Pending, restoring: bool, cx: &mut Context<Self>) {
        self.state = AccountState::Checking;
        cx.notify();
        let reply = self.check.check(pending.address, pending.key.address());
        self._check = Some(cx.spawn(async move |this, cx| {
            let result = reply
                .await
                .unwrap_or_else(|_| Err("the network thread stopped".into()));
            this.update(cx, |account, cx| {
                account.finish(pending, result, restoring, cx)
            })
            .ok();
        }));
    }

    fn finish(
        &mut self,
        pending: Pending,
        result: CheckResult,
        restoring: bool,
        cx: &mut Context<Self>,
    ) {
        let outcome = match result {
            Err(message) => Err(ConnectError::Check(message)),
            Ok(None) => Err(ConnectError::NotApproved),
            Ok(Some(Approval {
                grant:
                    AgentGrant {
                        valid_until: Some(valid_until),
                        ..
                    },
                ..
            })) if valid_until <= now_ms() => Err(ConnectError::AgentExpired { valid_until }),
            // A restored key is already saved; saving it again on every launch could only lose it.
            Ok(Some(approval)) if restoring => Ok(approval),
            Ok(Some(approval)) => self.remember(&pending).map(|()| approval),
        };
        self.state = match outcome {
            Ok(Approval {
                grant,
                max_builder_fee,
            }) => AccountState::Connected(Connected {
                address: pending.address,
                agent_address: pending.key.address(),
                agent_name: grant.name,
                valid_until: grant.valid_until,
                network: self.network,
                max_builder_fee,
            }),
            Err(error) => {
                // A revoked or expired agent will not come back; a network failure might pass.
                let revoked = matches!(
                    error,
                    ConnectError::NotApproved | ConnectError::AgentExpired { .. }
                );
                if restoring && revoked {
                    self.forget();
                }
                AccountState::Failed(error)
            }
        };
        self._check = None;
        cx.notify();
    }

    /// Replaces any saved account: its key leaves the store before the new one goes in.
    fn remember(&self, pending: &Pending) -> Result<(), ConnectError> {
        self.forget();
        self.keystore
            .save(
                &entry(self.network, &pending.address),
                &pending.key.to_hex(),
            )
            .map_err(ConnectError::Keystore)?;
        let mut settings = self.store.load();
        settings.account = Some(SavedAccount {
            address: pending.address.to_string(),
            network: network_name(self.network).into(),
        });
        self.store.save(&settings);
        Ok(())
    }

    fn forget(&self) {
        let mut settings = self.store.load();
        let Some(saved) = settings.account.take() else {
            return;
        };
        if let Err(error) = self
            .keystore
            .delete(&format!("{}:{}", saved.network, saved.address))
        {
            eprintln!("account: {error}");
        }
        self.store.save(&settings);
    }
}

fn parse(
    credentials: &Credentials,
    network: Network,
    now_ms: u64,
) -> Result<Pending, ConnectError> {
    let pending = match credentials {
        Credentials::Link(link) => match read_link(link, now_ms, chain(network)) {
            LinkRead::Ok(link) => Pending {
                address: link.address,
                key: link.agent_key,
            },
            LinkRead::Expired(link) => {
                return Err(ConnectError::LinkExpired {
                    valid_until: link.valid_until,
                });
            }
            LinkRead::WrongNetwork(link) => {
                return Err(ConnectError::WrongNetwork {
                    link: match link.network {
                        Chain::Mainnet => Network::Mainnet,
                        Chain::Testnet => Network::Testnet,
                    },
                    app: network,
                });
            }
            LinkRead::Invalid => return Err(ConnectError::InvalidLink),
        },
        Credentials::ApiWallet { address, key } => Pending {
            address: Address::parse(address.trim()).map_err(|_| ConnectError::InvalidAddress)?,
            key: PrivateKey::from_hex(key.trim()).map_err(|_| ConnectError::InvalidKey)?,
        },
    };
    if pending.key.address() == pending.address {
        return Err(ConnectError::MainWalletKey);
    }
    Ok(pending)
}

fn chain(network: Network) -> Chain {
    match network {
        Network::Mainnet => Chain::Mainnet,
        Network::Testnet => Chain::Testnet,
    }
}

/// As `settings.json` writes it.
fn network_name(network: Network) -> &'static str {
    match network {
        Network::Mainnet => "mainnet",
        Network::Testnet => "testnet",
    }
}

pub fn network_label(network: Network) -> &'static str {
    match network {
        Network::Mainnet => "Mainnet",
        Network::Testnet => "Testnet",
    }
}

/// The Keychain entry for an account's agent key.
fn entry(network: Network, address: &Address) -> String {
    format!("{}:{address}", network_name(network))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// `0x1234…abcd`.
pub fn short_address(address: &Address) -> String {
    let full = address.to_string();
    format!("{}…{}", &full[..6], &full[full.len() - 4..])
}

/// `Jan 14, 2027` in UTC, the web's `toLocaleDateString` with month short, day and year.
pub fn date(unix_ms: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Howard Hinnant's civil_from_days.
    let days = (unix_ms / 86_400_000) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{} {day}, {year}", MONTHS[(month - 1) as usize])
}

#[cfg(test)]
pub(crate) mod tests;
