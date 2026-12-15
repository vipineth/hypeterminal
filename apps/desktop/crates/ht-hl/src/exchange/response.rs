use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::ExchangeError;

/// What `{"status":"ok","response":{"type":…,"data":…}}` carried. Per-order failures are
/// statuses here, not errors: one order of a batch can fail while the others rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExchangeResponse {
    /// `{"type":"default"}`: accepted, nothing to report (noop, leverage, schedule cancel, …).
    Default,
    /// `order`, `modify` and `batchModify`: one status per order, in request order.
    Order(Vec<OrderStatus>),
    Cancel(Vec<CancelStatus>),
    /// Any other `type`, kept as sent.
    Other {
        kind: String,
        data: Value,
    },
}

/// Serializes back to the exchange's own shape, for readers written against the raw reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OrderStatus {
    Resting {
        oid: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cloid: Option<String>,
    },
    Filled {
        total_sz: String,
        avg_px: String,
        oid: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cloid: Option<String>,
    },
    Error(String),
    WaitingForFill,
    WaitingForTrigger,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CancelStatus {
    Success,
    Error(String),
}

#[derive(Deserialize)]
#[serde(tag = "status", content = "response", rename_all = "camelCase")]
enum Envelope {
    Ok(Value),
    Err(String),
}

#[derive(Deserialize)]
struct Statuses<T> {
    statuses: Vec<T>,
}

pub(super) fn parse(body: &[u8]) -> Result<ExchangeResponse, ExchangeError> {
    let response = match serde_json::from_slice(body).map_err(decode_error)? {
        Envelope::Ok(response) => response,
        Envelope::Err(message) => return Err(ExchangeError::Rejected(message)),
    };
    let kind = response["type"]
        .as_str()
        .ok_or_else(|| ExchangeError::Decode(format!("no response type in {response}")))?;
    let data = response.get("data").cloned().unwrap_or(Value::Null);
    Ok(match kind {
        "default" => ExchangeResponse::Default,
        "order" => ExchangeResponse::Order(statuses(data)?),
        "cancel" => ExchangeResponse::Cancel(statuses(data)?),
        other => ExchangeResponse::Other {
            kind: other.to_owned(),
            data,
        },
    })
}

fn statuses<T: DeserializeOwned>(data: Value) -> Result<Vec<T>, ExchangeError> {
    serde_json::from_value::<Statuses<T>>(data)
        .map(|data| data.statuses)
        .map_err(decode_error)
}

fn decode_error(error: serde_json::Error) -> ExchangeError {
    ExchangeError::Decode(error.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parsed(body: Value) -> Result<ExchangeResponse, ExchangeError> {
        parse(body.to_string().as_bytes())
    }

    #[test]
    fn reads_every_order_status() {
        let body = json!({"status": "ok", "response": {"type": "order", "data": {"statuses": [
            {"resting": {"oid": 77738308}},
            {"resting": {"oid": 1, "cloid": "0x00000000000000000000000000000abc"}},
            {"filled": {"totalSz": "0.02", "avgPx": "1891.4", "oid": 77747314}},
            {"error": "Order must have minimum value of $10."},
            "waitingForFill",
            "waitingForTrigger",
        ]}}});
        assert_eq!(
            parsed(body).unwrap(),
            ExchangeResponse::Order(vec![
                OrderStatus::Resting {
                    oid: 77738308,
                    cloid: None
                },
                OrderStatus::Resting {
                    oid: 1,
                    cloid: Some("0x00000000000000000000000000000abc".into())
                },
                OrderStatus::Filled {
                    total_sz: "0.02".into(),
                    avg_px: "1891.4".into(),
                    oid: 77747314,
                    cloid: None
                },
                OrderStatus::Error("Order must have minimum value of $10.".into()),
                OrderStatus::WaitingForFill,
                OrderStatus::WaitingForTrigger,
            ])
        );
    }

    #[test]
    fn statuses_serialize_back_to_the_exchange_shape() {
        let raw = json!([
            {"resting": {"oid": 1, "cloid": "0x00000000000000000000000000000abc"}},
            {"resting": {"oid": 2}},
            {"filled": {"totalSz": "0.02", "avgPx": "1891.4", "oid": 3}},
            {"error": "Order must have minimum value of $10."},
            "waitingForFill",
            "waitingForTrigger",
        ]);
        let statuses: Vec<OrderStatus> = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(&statuses).unwrap(), raw);
    }

    #[test]
    fn reads_cancels_default_and_unknown_types() {
        let cancel = json!({"status": "ok", "response": {"type": "cancel", "data": {"statuses": [
            "success", {"error": "Order was never placed, already canceled, or filled."}
        ]}}});
        assert_eq!(
            parsed(cancel).unwrap(),
            ExchangeResponse::Cancel(vec![
                CancelStatus::Success,
                CancelStatus::Error("Order was never placed, already canceled, or filled.".into()),
            ])
        );
        let default = json!({"status": "ok", "response": {"type": "default"}});
        assert_eq!(parsed(default).unwrap(), ExchangeResponse::Default);
        let twap = json!({"status": "ok", "response": {"type": "twapOrder", "data": {"status": {"running": {"twapId": 7}}}}});
        assert_eq!(
            parsed(twap).unwrap(),
            ExchangeResponse::Other {
                kind: "twapOrder".into(),
                data: json!({"status": {"running": {"twapId": 7}}})
            }
        );
    }

    #[test]
    fn a_refused_request_is_an_error() {
        let body = json!({"status": "err", "response": "User or API Wallet 0x0 does not exist."});
        assert!(matches!(
            parsed(body),
            Err(ExchangeError::Rejected(message)) if message.contains("does not exist")
        ));
        assert!(matches!(parse(b"<html>"), Err(ExchangeError::Decode(_))));
    }
}
