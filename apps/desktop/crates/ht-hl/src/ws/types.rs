//! Frames the Hyperliquid websocket sends. Prices and sizes stay API strings.

use std::borrow::Cow;
use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllMids {
    pub mids: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dex: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct L2Book {
    pub coin: String,
    pub time: u64,
    /// `[bids, asks]`, best price first.
    pub levels: [Vec<Level>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub px: String,
    pub sz: String,
    pub n: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trade {
    pub coin: String,
    /// `"B"` buy, `"A"` sell.
    pub side: String,
    pub px: String,
    pub sz: String,
    pub time: u64,
    pub hash: String,
    pub tid: u64,
    /// `[buyer, seller]`.
    pub users: [String; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candle {
    #[serde(rename = "t")]
    pub open_time: u64,
    #[serde(rename = "T")]
    pub close_time: u64,
    #[serde(rename = "s")]
    pub coin: String,
    #[serde(rename = "i")]
    pub interval: String,
    #[serde(rename = "o")]
    pub open: String,
    #[serde(rename = "c")]
    pub close: String,
    #[serde(rename = "h")]
    pub high: String,
    #[serde(rename = "l")]
    pub low: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "n")]
    pub trades: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionResponse {
    pub method: String,
    pub subscription: Value,
}

/// Payload of a data channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsData {
    AllMids(AllMids),
    L2Book(L2Book),
    Trades(Vec<Trade>),
    Candle(Candle),
}

impl WsData {
    pub fn channel(&self) -> &'static str {
        match self {
            WsData::AllMids(_) => "allMids",
            WsData::L2Book(_) => "l2Book",
            WsData::Trades(_) => "trades",
            WsData::Candle(_) => "candle",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ServerFrame {
    Data(WsData),
    SubscriptionResponse(SubscriptionResponse),
    Pong,
    Error(String),
    /// A channel this client does not model.
    Other {
        channel: String,
    },
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    channel: Cow<'a, str>,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
}

fn data<T: DeserializeOwned>(raw: Option<&RawValue>) -> serde_json::Result<T> {
    serde_json::from_str(raw.map_or("null", RawValue::get))
}

pub fn parse_frame(text: &str) -> serde_json::Result<ServerFrame> {
    let Envelope { channel, data: raw } = serde_json::from_str(text)?;
    Ok(match channel.as_ref() {
        "allMids" => ServerFrame::Data(WsData::AllMids(data(raw)?)),
        "l2Book" => ServerFrame::Data(WsData::L2Book(data(raw)?)),
        "trades" => ServerFrame::Data(WsData::Trades(data(raw)?)),
        "candle" => ServerFrame::Data(WsData::Candle(data(raw)?)),
        "subscriptionResponse" => ServerFrame::SubscriptionResponse(data(raw)?),
        "pong" => ServerFrame::Pong,
        "error" => ServerFrame::Error(data(raw)?),
        _ => ServerFrame::Other {
            channel: channel.into_owned(),
        },
    })
}
