//! The range checks `@nktkas/hyperliquid`'s schemas run before signing that the Rust signing types
//! do not encode: positive prices, JS safe integers, the builder fee cap, TWAP duration, leverage
//! and agent name length. Each error names the field path the SDK reports.

use std::fmt;

use crate::signing::{
    BuilderFee, L1Action, OrderKind, OrderRef, OrderWire, UserAction, UserSignedAction,
};

/// `Number.MAX_SAFE_INTEGER`: the SDK's `UnsignedInteger` and `Integer` stop here.
pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
pub const BUILDER_FEE_MAX: u32 = 1000;
pub const TWAP_MINUTES: std::ops::RangeInclusive<u32> = 5..=1440;
pub const AGENT_NAME_MAX: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionError {
    /// `p` or `triggerPx` that is zero as a double (`Number(x) > 0` fails).
    NotPositive {
        path: String,
    },
    /// An id, asset, time or amount past `Number.MAX_SAFE_INTEGER`.
    UnsafeInteger {
        path: String,
    },
    BuilderFeeTooHigh {
        path: String,
        fee: u32,
    },
    TwapMinutesOutOfRange {
        path: String,
        minutes: u32,
    },
    LeverageBelowOne,
    /// Counted in UTF-16 units, without a trailing ` valid_until <ms>`.
    AgentNameTooLong {
        length: usize,
    },
}

impl ActionError {
    /// The field path, dotted the way the SDK's validation issue reports it.
    pub fn path(&self) -> &str {
        match self {
            Self::NotPositive { path }
            | Self::UnsafeInteger { path }
            | Self::BuilderFeeTooHigh { path, .. }
            | Self::TwapMinutesOutOfRange { path, .. } => path,
            Self::LeverageBelowOne => "leverage",
            Self::AgentNameTooLong { .. } => "agentName",
        }
    }
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPositive { path } => write!(f, "{path} must be greater than zero"),
            Self::UnsafeInteger { path } => write!(f, "{path} is past 2^53 - 1"),
            Self::BuilderFeeTooHigh { fee, .. } => {
                write!(f, "builder fee {fee} is above {BUILDER_FEE_MAX}")
            }
            Self::TwapMinutesOutOfRange { minutes, .. } => {
                write!(f, "TWAP of {minutes} minutes is outside 5..=1440")
            }
            Self::LeverageBelowOne => f.write_str("leverage must be at least 1"),
            Self::AgentNameTooLong { length } => {
                write!(
                    f,
                    "agent name is {length} characters, above {AGENT_NAME_MAX}"
                )
            }
        }
    }
}

impl std::error::Error for ActionError {}

fn safe(value: u64, path: impl FnOnce() -> String) -> Result<(), ActionError> {
    if value > MAX_SAFE_INTEGER {
        return Err(ActionError::UnsafeInteger { path: path() });
    }
    Ok(())
}

fn positive(value: &str, path: impl FnOnce() -> String) -> Result<(), ActionError> {
    if value.parse::<f64>().is_ok_and(|number| number > 0.0) {
        return Ok(());
    }
    Err(ActionError::NotPositive { path: path() })
}

fn order(order: &OrderWire, at: &str) -> Result<(), ActionError> {
    safe(order.asset, || format!("{at}.a"))?;
    positive(order.price.as_str(), || format!("{at}.p"))?;
    if let OrderKind::Trigger { trigger_px, .. } = &order.kind {
        positive(trigger_px.as_str(), || format!("{at}.t.trigger.triggerPx"))?;
    }
    Ok(())
}

fn order_ref(oid: &OrderRef, at: &str) -> Result<(), ActionError> {
    match oid {
        OrderRef::Oid(oid) => safe(*oid, || at.to_owned()),
        OrderRef::Cloid(_) => Ok(()),
    }
}

fn builder(builder: Option<&BuilderFee>) -> Result<(), ActionError> {
    match builder {
        Some(builder) if builder.fee > BUILDER_FEE_MAX => Err(ActionError::BuilderFeeTooHigh {
            path: "builder.f".into(),
            fee: builder.fee,
        }),
        _ => Ok(()),
    }
}

/// Checks an L1 action, then the request's `expiresAfter`, in the order the SDK reports its first
/// issue. The nonce check is Rust's own: the SDK never validates its nonce, but a JS number
/// cannot carry one past 2^53 - 1.
pub fn validate_l1_action(
    action: &L1Action,
    nonce: u64,
    expires_after: Option<u64>,
) -> Result<(), ActionError> {
    match action {
        L1Action::Order(action) => {
            for (index, wire) in action.orders.iter().enumerate() {
                order(wire, &format!("orders.{index}"))?;
            }
            builder(action.builder.as_ref())?;
        }
        L1Action::Cancel(action) => {
            for (index, cancel) in action.cancels.iter().enumerate() {
                safe(cancel.asset, || format!("cancels.{index}.a"))?;
                safe(cancel.oid, || format!("cancels.{index}.o"))?;
            }
        }
        L1Action::CancelByCloid(action) => {
            for (index, cancel) in action.cancels.iter().enumerate() {
                safe(cancel.asset, || format!("cancels.{index}.asset"))?;
            }
        }
        L1Action::Modify(action) => {
            order_ref(&action.oid, "oid")?;
            order(&action.order, "order")?;
        }
        L1Action::BatchModify(action) => {
            for (index, modify) in action.modifies.iter().enumerate() {
                order_ref(&modify.oid, &format!("modifies.{index}.oid"))?;
                order(&modify.order, &format!("modifies.{index}.order"))?;
            }
        }
        L1Action::ScheduleCancel(action) => {
            if let Some(time) = action.time {
                safe(time, || "time".into())?;
            }
        }
        L1Action::UpdateLeverage(action) => {
            safe(action.asset, || "asset".into())?;
            if action.leverage < 1 {
                return Err(ActionError::LeverageBelowOne);
            }
        }
        L1Action::UpdateIsolatedMargin(action) => {
            safe(action.asset, || "asset".into())?;
            safe(action.ntli.unsigned_abs(), || "ntli".into())?;
        }
        L1Action::TwapOrder(action) => {
            safe(action.twap.asset, || "twap.a".into())?;
            if !TWAP_MINUTES.contains(&action.twap.minutes) {
                return Err(ActionError::TwapMinutesOutOfRange {
                    path: "twap.m".into(),
                    minutes: action.twap.minutes,
                });
            }
        }
        L1Action::TwapCancel(action) => {
            safe(action.asset, || "a".into())?;
            safe(action.twap_id, || "t".into())?;
        }
        L1Action::Noop => {}
    }
    if let Some(expires_after) = expires_after {
        safe(expires_after, || "expiresAfter".into())?;
    }
    safe(nonce, || "nonce".into())
}

/// Checks a user-signed action, then its nonce (`time` on the transfer actions that name it so),
/// which, as for L1 actions, only Rust checks.
pub fn validate_user_action(action: &UserSignedAction) -> Result<(), ActionError> {
    let nonce_field = match &action.action {
        UserAction::ApproveAgent { agent_name, .. } => {
            let length = base_agent_name(agent_name).encode_utf16().count();
            if length > AGENT_NAME_MAX {
                return Err(ActionError::AgentNameTooLong { length });
            }
            "nonce"
        }
        UserAction::UsdSend { .. } | UserAction::SpotSend { .. } | UserAction::Withdraw3 { .. } => {
            "time"
        }
        UserAction::ApproveBuilderFee { .. }
        | UserAction::UsdClassTransfer { .. }
        | UserAction::SendAsset { .. } => "nonce",
    };
    safe(action.nonce, || nonce_field.into())
}

/// The name without a trailing ` valid_until <digits>`.
fn base_agent_name(name: &str) -> &str {
    const MARKER: &str = " valid_until ";
    match name.rfind(MARKER) {
        Some(at) => {
            let digits = &name[at + MARKER.len()..];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                &name[..at]
            } else {
                name
            }
        }
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_names_drop_the_expiry_and_count_utf16_units() {
        assert_eq!(base_agent_name("desk valid_until 123"), "desk");
        assert_eq!(
            base_agent_name("desk valid_until 12a"),
            "desk valid_until 12a"
        );
        assert_eq!(base_agent_name("desk valid_until "), "desk valid_until ");
        assert_eq!("🙂".encode_utf16().count(), 2);
    }
}
