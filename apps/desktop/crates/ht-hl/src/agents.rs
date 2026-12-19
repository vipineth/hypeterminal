//! Whether an agent may trade an account. `extraAgents` lists the account's named agents (API
//! wallets, the web's device links) with their expiry; an unnamed agent shows only in its own
//! `userRole`.

use ht_core::signing::Address;
use serde::Deserialize;

use crate::info::{InfoClient, InfoError, InfoRequest};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraAgent {
    pub address: Address,
    pub name: String,
    /// Unix ms. `None` never expires.
    pub valid_until: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "role", content = "data", rename_all = "camelCase")]
pub enum UserRole {
    Missing,
    User,
    Vault,
    Agent { user: Address },
    SubAccount { master: Address },
}

/// The approval Hyperliquid holds for an agent of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentGrant {
    /// `None` for the account's unnamed agent.
    pub name: Option<String>,
    pub valid_until: Option<u64>,
}

/// `None` when `agent` is not an agent of `account`. Expiry is the caller's to judge.
pub async fn agent_grant(
    info: &InfoClient,
    account: Address,
    agent: Address,
) -> Result<Option<AgentGrant>, InfoError> {
    let agents: Vec<ExtraAgent> = info
        .request(&InfoRequest::ExtraAgents { user: account })
        .await?;
    if let Some(named) = agents.into_iter().find(|named| named.address == agent) {
        return Ok(Some(AgentGrant {
            name: Some(named.name),
            valid_until: named.valid_until,
        }));
    }
    let role: UserRole = info.request(&InfoRequest::UserRole { user: agent }).await?;
    Ok(
        matches!(role, UserRole::Agent { user } if user == account).then_some(AgentGrant {
            name: None,
            valid_until: None,
        }),
    )
}

/// `maxBuilderFee`: the most `builder` may charge `account`, in tenths of a basis point. 0 when
/// the account never approved it. Only the account's own wallet can approve one, never an agent.
pub async fn max_builder_fee(
    info: &InfoClient,
    account: Address,
    builder: Address,
) -> Result<u32, InfoError> {
    info.request(&InfoRequest::MaxBuilderFee {
        user: account,
        builder,
    })
    .await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn decodes_the_info_replies() {
        let agents: Vec<ExtraAgent> = serde_json::from_value(json!([
            {"name": "HT Mobile valid_until 1802329178256", "address": "0x00000000000000000000000000000000000000aa", "validUntil": 1802329178256u64},
            {"name": "bot", "address": "0x00000000000000000000000000000000000000BB", "validUntil": null},
        ]))
        .unwrap();
        assert_eq!(agents[0].valid_until, Some(1802329178256));
        assert_eq!(
            agents[1].address,
            Address::parse("0x00000000000000000000000000000000000000bb").unwrap()
        );

        let role = |value| serde_json::from_value::<UserRole>(value).unwrap();
        assert_eq!(role(json!({"role": "missing"})), UserRole::Missing);
        assert_eq!(role(json!({"role": "user"})), UserRole::User);
        assert_eq!(
            role(
                json!({"role": "agent", "data": {"user": "0x00000000000000000000000000000000000000aa"}})
            ),
            UserRole::Agent {
                user: Address::parse("0x00000000000000000000000000000000000000aa").unwrap()
            }
        );
        assert!(matches!(
            role(
                json!({"role": "subAccount", "data": {"master": "0x00000000000000000000000000000000000000aa"}})
            ),
            UserRole::SubAccount { .. }
        ));
    }
}
