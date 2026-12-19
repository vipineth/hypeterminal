//! The web app's device link (`apps/terminal/src/lib/phone-link/link-payload.ts`): a URL whose
//! fragment is base64url JSON `{v: 1, address, key, network, validUntil}`. The web approves `key`
//! as an agent of `address` with the main wallet before it shows the link, so a desktop that reads
//! it can trade the account without that wallet. `readPhoneLink` ported with its JS semantics:
//! `fixtures/vectors/link.json` is the TS run over a grid, and the parity test asserts every case.

mod base64;

use serde_json::{Map, Value};

use crate::js;
use crate::signing::{Address, Chain, PrivateKey};

/// The account a link grants, and the agent key that trades it.
#[derive(Debug)]
pub struct PhoneLink {
    pub address: Address,
    pub agent_key: PrivateKey,
    pub agent_address: Address,
    pub network: Chain,
    /// Unix ms. The agent stops working at this time.
    pub valid_until: u64,
}

/// `PhoneLinkReadResult`. Expired and wrong-network links still carry what they grant, so the
/// caller can say which account and network they were for.
#[derive(Debug)]
pub enum LinkRead {
    Ok(PhoneLink),
    Expired(PhoneLink),
    WrongNetwork(PhoneLink),
    Invalid,
}

/// `readPhoneLink(value, {nowMs, network})`: a full link, `#fragment`, or the bare fragment.
pub fn read_link(value: &str, now_ms: u64, network: Chain) -> LinkRead {
    let Some(link) = decode_fragment(value) else {
        return LinkRead::Invalid;
    };
    if link.valid_until <= now_ms {
        LinkRead::Expired(link)
    } else if link.network != network {
        LinkRead::WrongNetwork(link)
    } else {
        LinkRead::Ok(link)
    }
}

fn decode_fragment(value: &str) -> Option<PhoneLink> {
    let fragment = value
        .split_once('#')
        .map_or(value, |(_, fragment)| fragment);
    let base64: String = js::trim(fragment)
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    let text = base64::atob(&base64)?;
    let Value::Object(payload) = serde_json::from_str(&text).ok()? else {
        return None;
    };
    parse_payload(&payload)
}

/// The zod `payloadSchema`, then `privateKeyToAccount(key)`.
fn parse_payload(payload: &Map<String, Value>) -> Option<PhoneLink> {
    if payload.get("v")?.as_f64()? != 1.0 {
        return None;
    }
    let address = Address::parse(hex_field(payload, "address", 40)?).ok()?;
    let agent_key = PrivateKey::from_hex(hex_field(payload, "key", 64)?).ok()?;
    let network = match payload.get("network")?.as_str()? {
        "Mainnet" => Chain::Mainnet,
        "Testnet" => Chain::Testnet,
        _ => return None,
    };
    let valid_until = positive_safe_integer(payload.get("validUntil")?)?;
    Some(PhoneLink {
        address,
        agent_address: agent_key.address(),
        agent_key,
        network,
        valid_until,
    })
}

/// `/^0x[0-9a-fA-F]{digits}$/`: a lowercase `0x` only, which `Address::parse` alone would widen.
fn hex_field<'a>(payload: &'a Map<String, Value>, name: &str, digits: usize) -> Option<&'a str> {
    let value = payload.get(name)?.as_str()?;
    let hex = value.strip_prefix("0x")?;
    (hex.len() == digits && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(value)
}

/// `z.number().int().positive()`: JSON writes `1.9e12` and `1.0` as integers too, and zod 4
/// accepts only safe integers.
fn positive_safe_integer(value: &Value) -> Option<u64> {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    let number = value.as_f64()?;
    (number.fract() == 0.0 && (1.0..=MAX_SAFE_INTEGER).contains(&number)).then_some(number as u64)
}
