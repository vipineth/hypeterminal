use std::time::Duration;

use ht_core::signing::Address;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Network;
use crate::ws::types::Candle;

/// Same default as the web SDK's `HttpTransport`.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Body of a POST to `/info`. The response shape is the caller's choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InfoRequest {
    Meta {
        #[serde(skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    MetaAndAssetCtxs {
        #[serde(skip_serializing_if = "Option::is_none")]
        dex: Option<String>,
    },
    SpotMeta,
    SpotMetaAndAssetCtxs,
    PerpDexs,
    AllPerpMetas,
    OutcomeMeta,
    /// Answers with `Vec<Candle>`, oldest first, at most 5000 per request.
    CandleSnapshot {
        req: CandleRange,
    },
    /// The account's named agents (API wallets), with their expiry.
    ExtraAgents {
        user: Address,
    },
    /// What an address is: a plain user, a vault, a sub-account, or some account's agent.
    UserRole {
        user: Address,
    },
    /// Every coin's book mid, by coin.
    AllMids,
    /// The account's resting orders on the main dex, as the web's open orders table reads them.
    FrontendOpenOrders {
        user: Address,
    },
    /// The account's main-dex perp state: positions and margin.
    ClearinghouseState {
        user: Address,
    },
    /// The account's most recent fills, newest first, each with its cloid.
    UserFills {
        user: Address,
    },
    /// The most `builder` may charge `user` per order, in tenths of a basis point.
    MaxBuilderFee {
        user: Address,
        builder: Address,
    },
}

/// The candles of one coin and interval that open within `[start_time, end_time]`, in ms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandleRange {
    pub coin: String,
    /// `"1m"` through `"1M"`, as the candle websocket names them.
    pub interval: String,
    pub start_time: u64,
    pub end_time: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum InfoError {
    #[error("info request failed: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("info request returned {status}: {body}")]
    Status { status: u16, body: String },
    #[error("info response did not decode: {0}")]
    Decode(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct InfoClient {
    http: reqwest::Client,
    url: String,
}

impl InfoClient {
    pub fn new(network: Network) -> Self {
        Self::with_base_url(network.api_url())
    }

    pub fn with_base_url(base_url: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("reqwest client with static config builds");
        Self {
            http,
            url: format!("{}/info", base_url.trim_end_matches('/')),
        }
    }

    pub async fn request<T: DeserializeOwned>(
        &self,
        request: &InfoRequest,
    ) -> Result<T, InfoError> {
        let response = self.http.post(&self.url).json(request).send().await?;
        let status = response.status();
        let body = response.bytes().await?;
        if !status.is_success() {
            return Err(InfoError::Status {
                status: status.as_u16(),
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }
        Ok(serde_json::from_slice(&body)?)
    }

    pub async fn candle_snapshot(&self, range: CandleRange) -> Result<Vec<Candle>, InfoError> {
        self.request(&InfoRequest::CandleSnapshot { req: range })
            .await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn btc_1h(start_time: u64, end_time: u64) -> CandleRange {
        CandleRange {
            coin: "BTC".into(),
            interval: "1h".into(),
            start_time,
            end_time,
        }
    }

    #[test]
    fn candle_snapshot_nests_the_range_under_req() {
        let body = serde_json::to_value(InfoRequest::CandleSnapshot { req: btc_1h(1, 2) }).unwrap();
        assert_eq!(
            body,
            json!({
                "type": "candleSnapshot",
                "req": {"coin": "BTC", "interval": "1h", "startTime": 1, "endTime": 2},
            })
        );
    }

    #[test]
    fn account_requests_name_the_user() {
        let user = Address::from_bytes([0xab; 20]);
        let hex = format!("0x{}", "ab".repeat(20));
        assert_eq!(
            serde_json::to_value(InfoRequest::FrontendOpenOrders { user }).unwrap(),
            json!({"type": "frontendOpenOrders", "user": hex})
        );
        assert_eq!(
            serde_json::to_value(InfoRequest::ClearinghouseState { user }).unwrap(),
            json!({"type": "clearinghouseState", "user": hex})
        );
        assert_eq!(
            serde_json::to_value(InfoRequest::AllMids).unwrap(),
            json!({"type": "allMids"})
        );
        let builder = Address::from_bytes([0xcd; 20]);
        assert_eq!(
            serde_json::to_value(InfoRequest::MaxBuilderFee { user, builder }).unwrap(),
            json!({"type": "maxBuilderFee", "user": hex, "builder": format!("0x{}", "cd".repeat(20))})
        );
    }

    #[test]
    fn candle_snapshot_response_decodes() {
        // Two mainnet BTC 1h candles, as sent.
        let body = r#"[
            {"t":1797278400000,"T":1797281999999,"s":"BTC","i":"1h","o":"46789.0","c":"46492.0","h":"46860.0","l":"46481.0","v":"1554.26527","n":12129},
            {"t":1797282000000,"T":1797285599999,"s":"BTC","i":"1h","o":"46501.0","c":"46378.0","h":"46525.0","l":"46123.0","v":"3528.44043","n":25100}
        ]"#;
        let candles: Vec<Candle> = serde_json::from_str(body).unwrap();
        assert_eq!(candles.len(), 2);
        let first = &candles[0];
        assert_eq!(first.open_time, 1_797_278_400_000);
        assert_eq!(first.close_time, 1_797_281_999_999);
        assert_eq!(
            (first.coin.as_str(), first.interval.as_str()),
            ("BTC", "1h")
        );
        assert_eq!(
            [
                &first.open,
                &first.high,
                &first.low,
                &first.close,
                &first.volume
            ],
            ["46789.0", "46860.0", "46481.0", "46492.0", "1554.26527"]
        );
        assert_eq!(first.trades, 12129);
    }

    /// Read-only mainnet check. Run with `cargo test -- --ignored live_`.
    #[tokio::test]
    #[ignore]
    async fn live_candle_snapshot_returns_the_last_day_of_btc_hours() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let hour = 3_600_000;
        let candles = InfoClient::new(Network::Mainnet)
            .candle_snapshot(btc_1h(now - 24 * hour, now))
            .await
            .unwrap();
        assert!(
            (24..=25).contains(&candles.len()),
            "{} candles",
            candles.len()
        );
        assert!(
            candles
                .windows(2)
                .all(|w| w[1].open_time - w[0].open_time == hour)
        );
        assert!(
            candles
                .iter()
                .all(|c| c.coin == "BTC" && c.interval == "1h")
        );
        let last = candles.last().unwrap();
        assert!(now - last.open_time < hour, "the open candle is included");
    }
}
