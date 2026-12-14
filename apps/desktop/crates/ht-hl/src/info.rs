use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Network;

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
}
