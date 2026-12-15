//! POST `/exchange`: sign an L1 action with a fresh nonce, send the SDK's exact body, and type the
//! reply. Mainnet is refused unless the client holds a [`MainnetOptIn`].

mod nonce;
mod response;

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use ht_core::order_plan::{ActionError, validate_l1_action};
use ht_core::signing::{Chain, L1Action, PrivateKey, sign_l1_action};

use crate::Network;

pub use nonce::NonceSource;
pub use response::{CancelStatus, ExchangeResponse, OrderStatus};

/// Same default as the web SDK's `HttpTransport`.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The process's one nonce source: every client draws from it, so an agent's nonces keep rising
/// across clients, network switches and session rebuilds for as long as the process runs.
///
/// Known limit: two processes signing for one agent (two copies of the app, or the app and a
/// test) each keep their own, so both can sign the same millisecond, and a restart after the
/// clock stepped back can repeat an old nonce; Hyperliquid then refuses the second action. The
/// web shares a high-water mark across tabs (a held lane lock plus `localStorage`); the desktop
/// has no store every such process shares.
static NONCES: LazyLock<Arc<NonceSource>> = LazyLock::new(Arc::default);

/// The user's explicit choice to send real actions on mainnet. Nothing makes one implicitly, and
/// no test does: a client without it refuses mainnet before any IO.
#[derive(Debug, Clone, Copy)]
pub struct MainnetOptIn(());

impl MainnetOptIn {
    pub fn user_confirmed() -> Self {
        Self(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExchangeError {
    #[error("refusing to send to mainnet without an explicit opt-in")]
    MainnetRefused,
    /// The action fails a check the web's SDK runs before signing; nothing was signed or sent.
    #[error("{0}")]
    Invalid(ActionError),
    #[error("exchange request failed: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("exchange request returned {status}: {body}")]
    Status { status: u16, body: String },
    #[error("exchange response did not decode: {0}")]
    Decode(String),
    /// `{"status":"err","response":"…"}`: Hyperliquid refused the whole request.
    #[error("exchange rejected the request: {0}")]
    Rejected(String),
}

/// One network's exchange endpoint. Every client shares the process's nonce source, so each
/// signer's nonces stay strictly increasing.
#[derive(Debug, Clone)]
pub struct ExchangeClient {
    http: reqwest::Client,
    url: String,
    network: Network,
    mainnet: Option<MainnetOptIn>,
    nonces: Arc<NonceSource>,
}

impl ExchangeClient {
    pub fn new(network: Network) -> Self {
        Self::with_base_url(network, network.api_url())
    }

    /// `network` still picks the signing chain and the mainnet guard; only the host changes.
    pub fn with_base_url(network: Network, base_url: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("reqwest client with static config builds");
        Self {
            http,
            url: format!("{}/exchange", base_url.trim_end_matches('/')),
            network,
            mainnet: None,
            nonces: NONCES.clone(),
        }
    }

    pub fn allow_mainnet(mut self, opt_in: MainnetOptIn) -> Self {
        self.mainnet = Some(opt_in);
        self
    }

    /// Checks `action` as the SDK would, signs it as `key` (an agent, or the account itself) and
    /// sends it.
    pub async fn send_l1(
        &self,
        key: &PrivateKey,
        action: &L1Action,
    ) -> Result<ExchangeResponse, ExchangeError> {
        let chain = match (self.network, self.mainnet) {
            (Network::Testnet, _) => Chain::Testnet,
            (Network::Mainnet, Some(_)) => Chain::Mainnet,
            (Network::Mainnet, None) => return Err(ExchangeError::MainnetRefused),
        };
        let nonce = self.nonces.next(&key.address());
        validate_l1_action(action, nonce, None).map_err(ExchangeError::Invalid)?;
        let request = sign_l1_action(key, action, nonce, chain, None, None);
        let response = self
            .http
            .post(&self.url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(request.body)
            .send()
            .await?;
        let status = response.status();
        let body = response.bytes().await?;
        if !status.is_success() {
            return Err(ExchangeError::Status {
                status: status.as_u16(),
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        response::parse(&body)
    }
}

#[cfg(test)]
mod tests {
    use ht_core::signing::Address;

    use super::*;

    /// A network switch builds a new client for the same agent; so does a second client in the
    /// same process. Neither may hand out a nonce the agent already used.
    #[test]
    fn every_client_in_the_process_shares_each_signers_nonces() {
        let agent = Address::from_bytes([0x7e; 20]);
        let first = ExchangeClient::new(Network::Testnet);
        let used = first.nonces.next_at(&agent, 1_000);
        let rebuilt = ExchangeClient::new(Network::Testnet);
        assert!(
            rebuilt.nonces.next_at(&agent, 1_000) > used,
            "same millisecond"
        );
        let other = ExchangeClient::with_base_url(Network::Mainnet, "http://127.0.0.1:9");
        assert!(
            other.nonces.next_at(&agent, 900) > used,
            "the clock stepped back"
        );
    }
}
