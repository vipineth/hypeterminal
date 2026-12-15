//! What an order toast shows for an exchange reply: `lib/trade/leg-state.ts` (`toLegState`), the
//! reply-reading half of `lib/trade/extract-order-status.ts` (`interpretOrderStatuses`, and
//! `reportSettlement`'s `answered` branch for orders and TWAPs) and `getOutcomeLabel` from
//! `components/trade/tradebox/order-toast.tsx`. Messages are the English source strings of the
//! web's lingui `t` macros, filled the same way.

use serde_json::Value;

use crate::big::Big;
use crate::order_plan::{LegRole, PlanLeg};

pub const NO_EXCHANGE_RESPONSE: &str = "No response from exchange";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacedOutcome {
    Filled,
    Resting,
    TriggerSet,
}

/// One leg as the exchange answered it. Empty strings are kept as sent: the web treats them as
/// absent, and so does every reader here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegState {
    Placed {
        outcome: PlacedOutcome,
        filled_sz: Option<String>,
        avg_px: Option<String>,
    },
    Rejected {
        reason: Option<String>,
    },
    Canceled {
        market_settled: bool,
    },
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderOutcome {
    Filled,
    PartiallyFilled,
    Resting,
    TriggerSet,
    TwapStarted,
}

impl From<PlacedOutcome> for OrderOutcome {
    fn from(outcome: PlacedOutcome) -> Self {
        match outcome {
            PlacedOutcome::Filled => Self::Filled,
            PlacedOutcome::Resting => Self::Resting,
            PlacedOutcome::TriggerSet => Self::TriggerSet,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderResult {
    Placed {
        outcome: OrderOutcome,
        detail: Option<String>,
        avg_px: Option<String>,
    },
    Failed(String),
    Canceled(String),
    Unknown(String),
    NotSent(String),
}

impl OrderResult {
    fn error(&self) -> Option<&str> {
        match self {
            Self::Placed { .. } => None,
            Self::Failed(error)
            | Self::Canceled(error)
            | Self::Unknown(error)
            | Self::NotSent(error) => Some(error),
        }
    }
}

fn placed(outcome: PlacedOutcome) -> LegState {
    LegState::Placed {
        outcome,
        filled_sz: None,
        avg_px: None,
    }
}

/// `toLegState`: one entry of an order reply's `statuses`.
pub fn to_leg_state(status: &Value) -> LegState {
    match status {
        Value::String(text) if text == "waitingForTrigger" => placed(PlacedOutcome::TriggerSet),
        Value::String(text) if text == "waitingForFill" => placed(PlacedOutcome::Resting),
        Value::Object(fields) => {
            if let Some(Value::String(error)) = fields.get("error") {
                return LegState::Rejected {
                    reason: Some(error.clone()),
                };
            }
            if fields.contains_key("resting") {
                return placed(PlacedOutcome::Resting);
            }
            if let Some(Value::String(total)) = fields.get("filled").and_then(|f| f.get("totalSz"))
            {
                let avg_px = fields["filled"].get("avgPx").and_then(Value::as_str);
                return LegState::Placed {
                    outcome: PlacedOutcome::Filled,
                    filled_sz: Some(total.clone()),
                    avg_px: avg_px.map(str::to_owned),
                };
            }
            placed(PlacedOutcome::Filled)
        }
        _ => placed(PlacedOutcome::Filled),
    }
}

/// `interpretOrderStatuses` over statuses already read with [`to_leg_state`].
pub fn interpret_order_statuses(
    states: &[LegState],
    legs: &[PlanLeg],
    sizes: &[String],
) -> OrderResult {
    if states.is_empty() {
        return OrderResult::Failed(NO_EXCHANGE_RESPONSE.to_owned());
    }
    summarize_leg_states(states, legs, sizes)
}

/// `reportSettlement` on an `answered` order request (`reportAnswered`): `response` is the
/// `response` of `{"status":"ok","response":{type,data}}`.
pub fn interpret_order_reply(response: &Value, legs: &[PlanLeg], sizes: &[String]) -> OrderResult {
    let statuses = response
        .get("data")
        .and_then(|data| data.get("statuses"))
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut states: Vec<LegState> = statuses.iter().map(to_leg_state).collect();
    let all_rejected = states
        .iter()
        .all(|state| matches!(state, LegState::Rejected { .. }));
    if states.is_empty() || states.len() >= legs.len() || all_rejected {
        return interpret_order_statuses(&states, legs, sizes);
    }
    states.resize(legs.len(), LegState::Missing);
    let result = summarize_leg_states(&states, legs, sizes);
    match result.error() {
        Some(error) => OrderResult::Unknown(lingui(format!(
            "{error}. It will not be sent again. Check open orders."
        ))),
        None => result,
    }
}

/// `reportSettlement` on an `answered` TWAP request (`reportTwapReply`).
pub fn interpret_twap_reply(response: &Value) -> OrderResult {
    let status = response
        .get("data")
        .and_then(|data| data.get("status"))
        .and_then(Value::as_object);
    match status {
        Some(status) => match status.get("error") {
            Some(Value::String(error)) => OrderResult::Failed(error.clone()),
            _ if status.contains_key("running") => OrderResult::Placed {
                outcome: OrderOutcome::TwapStarted,
                detail: None,
                avg_px: None,
            },
            _ => OrderResult::Failed(NO_EXCHANGE_RESPONSE.to_owned()),
        },
        None => OrderResult::Failed(NO_EXCHANGE_RESPONSE.to_owned()),
    }
}

/// `getOutcomeLabel`.
pub fn outcome_label(outcome: OrderOutcome) -> &'static str {
    match outcome {
        OrderOutcome::Filled => "Filled",
        OrderOutcome::PartiallyFilled => "Partly filled",
        OrderOutcome::Resting => "Placed",
        OrderOutcome::TriggerSet => "Set",
        OrderOutcome::TwapStarted => "Running",
    }
}

/// A leg past the end of `legs` is the web's `UNNAMED_LEG`: role `order`.
fn role_at(legs: &[PlanLeg], index: usize) -> LegRole {
    legs.get(index).map_or(LegRole::Order, |leg| leg.role)
}

fn is_child(role: LegRole) -> bool {
    matches!(role, LegRole::TakeProfit | LegRole::StopLoss)
}

/// A JS string as a condition: `undefined` and `""` are both false.
fn truthy(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

fn summarize_leg_states(states: &[LegState], legs: &[PlanLeg], sizes: &[String]) -> OrderResult {
    if states
        .iter()
        .all(|state| matches!(state, LegState::Placed { .. }))
    {
        return summarize_placed(states, legs, sizes);
    }
    fn reason(state: &LegState) -> Option<&str> {
        match state {
            LegState::Rejected { reason } => reason.as_deref(),
            _ => None,
        }
    }
    let only_reason = reason(&states[0]);
    if states.iter().all(|state| reason(state) == only_reason)
        && let Some(only) = only_reason.filter(|reason| !reason.is_empty())
    {
        return OrderResult::Failed(only.to_owned());
    }
    let market_settled = states.iter().all(|state| {
        matches!(
            state,
            LegState::Canceled {
                market_settled: true
            }
        )
    });
    let description = describe_leg_states(states, legs, sizes);
    if market_settled {
        OrderResult::Canceled(description)
    } else {
        OrderResult::Failed(description)
    }
}

fn summarize_placed(states: &[LegState], legs: &[PlanLeg], sizes: &[String]) -> OrderResult {
    let (outcome, detail) = summarize_placed_outcomes(states, legs);
    let avg_px = sole_fill_price(states, legs);
    let short_fills: Vec<String> = states
        .iter()
        .enumerate()
        .filter_map(|(index, state)| {
            describe_short_fill(&leg_name(legs.get(index), index), state, sizes.get(index))
        })
        .collect();
    if short_fills.is_empty() {
        return OrderResult::Placed {
            outcome,
            detail,
            avg_px,
        };
    }
    let detail = detail
        .into_iter()
        .chain(short_fills)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(". ");
    OrderResult::Placed {
        outcome: OrderOutcome::PartiallyFilled,
        detail: Some(detail),
        avg_px,
    }
}

fn sole_fill_price(states: &[LegState], legs: &[PlanLeg]) -> Option<String> {
    let mut entries = states
        .iter()
        .enumerate()
        .filter(|(index, _)| !is_child(role_at(legs, *index)));
    let (_, only) = entries.next()?;
    if entries.next().is_some() {
        return None;
    }
    match only {
        LegState::Placed {
            outcome: PlacedOutcome::Filled,
            avg_px,
            ..
        } => avg_px.clone(),
        _ => None,
    }
}

fn describe_short_fill(name: &str, state: &LegState, size: Option<&String>) -> Option<String> {
    let LegState::Placed { filled_sz, .. } = state else {
        return None;
    };
    let filled_sz = truthy(filled_sz.as_ref())?;
    let size = truthy(size)?;
    let filled = Big::to_big(filled_sz)?;
    let ordered = Big::to_big(size)?;
    if filled >= ordered {
        return None;
    }
    let rest = ordered.minus(&filled).to_js_string();
    Some(lingui(format!(
        "{name} partially filled: {filled_sz} of {size}, {rest} not filled"
    )))
}

fn summarize_placed_outcomes(
    states: &[LegState],
    legs: &[PlanLeg],
) -> (OrderOutcome, Option<String>) {
    let outcomes: Vec<PlacedOutcome> = states
        .iter()
        .enumerate()
        .filter_map(|(index, state)| match state {
            LegState::Placed { outcome, .. } if !is_child(role_at(legs, index)) => Some(*outcome),
            _ => None,
        })
        .collect();
    let primary = match states.first() {
        Some(LegState::Placed { outcome, .. }) => *outcome,
        _ => PlacedOutcome::Resting,
    };
    let first = outcomes.first().copied();
    if outcomes.iter().all(|outcome| Some(*outcome) == first) {
        return (first.unwrap_or(primary).into(), None);
    }
    let total = outcomes.len();
    let filled = outcomes
        .iter()
        .filter(|outcome| **outcome == PlacedOutcome::Filled)
        .count();
    let resting = total - filled;
    (
        OrderOutcome::PartiallyFilled,
        Some(lingui(format!(
            "{filled} of {total} legs filled, {resting} placed"
        ))),
    )
}

fn describe_leg_states(states: &[LegState], legs: &[PlanLeg], sizes: &[String]) -> String {
    let is_placed_scale_leg = |index: usize, state: &LegState| {
        matches!(state, LegState::Placed { .. }) && role_at(legs, index) == LegRole::ScaleLeg
    };
    let placed_scale_legs = states
        .iter()
        .enumerate()
        .filter(|(index, state)| is_placed_scale_leg(*index, state))
        .count();
    let mut sentences: Vec<String> = Vec::with_capacity(states.len() + 1);
    if placed_scale_legs > 0 {
        sentences.push(lingui(format!(
            "{placed_scale_legs} of {} legs placed",
            states.len()
        )));
    }
    sentences.extend(
        states
            .iter()
            .enumerate()
            .filter(|(index, state)| !is_placed_scale_leg(*index, state))
            .map(|(index, state)| {
                describe_leg_state(legs.get(index), index, state, sizes.get(index))
            }),
    );
    sentences.join(". ")
}

fn describe_leg_state(
    leg: Option<&PlanLeg>,
    index: usize,
    state: &LegState,
    size: Option<&String>,
) -> String {
    let name = leg_name(leg, index);
    match state {
        LegState::Placed { outcome, .. } => {
            describe_short_fill(&name, state, size).unwrap_or_else(|| {
                describe_placed_leg(&name, leg.map_or(LegRole::Order, |leg| leg.role), *outcome)
            })
        }
        LegState::Rejected { reason } => match truthy(reason.as_ref()) {
            Some(reason) => lingui(format!("{name} rejected: {reason}")),
            None => lingui(format!("{name} rejected")),
        },
        LegState::Canceled {
            market_settled: true,
        } => lingui(format!("{name} canceled: Market settled")),
        LegState::Canceled {
            market_settled: false,
        } => lingui(format!("{name} canceled")),
        LegState::Missing => lingui(format!("{name} not found on the exchange")),
    }
}

fn describe_placed_leg(name: &str, role: LegRole, outcome: PlacedOutcome) -> String {
    if is_child(role) || outcome == PlacedOutcome::TriggerSet {
        return lingui(format!("{name} set"));
    }
    if outcome == PlacedOutcome::Resting {
        return lingui(format!("{name} placed"));
    }
    lingui(format!("{name} filled"))
}

/// `getLegName`. A plan leg's price is never empty, so a scale leg always names its price.
fn leg_name(leg: Option<&PlanLeg>, index: usize) -> String {
    let Some(leg) = leg else {
        return "Order".to_owned();
    };
    match leg.role {
        LegRole::Entry => "Entry".to_owned(),
        LegRole::TakeProfit => "Take profit".to_owned(),
        LegRole::StopLoss => "Stop loss".to_owned(),
        LegRole::ScaleLeg => lingui(format!("Leg {} at {}", index + 1, leg.price.as_str())),
        LegRole::Order => "Order".to_owned(),
    }
}

/// Lingui decodes `\uXXXX` and `\xXX` in every interpolated message after filling it in,
/// exchange text included. `String.fromCharCode` of a lone surrogate has no Rust `char`.
fn lingui(message: String) -> String {
    if !message.contains('\\') {
        return message;
    }
    let mut out = String::with_capacity(message.len());
    let mut rest = message.as_str();
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let digits = match tail.as_bytes().first() {
            Some(b'u') => 4,
            Some(b'x') => 2,
            _ => 0,
        };
        let hex = tail
            .get(1..=digits)
            .filter(|hex| digits > 0 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        match hex {
            Some(hex) => {
                let code = u32::from_str_radix(hex, 16).expect("hex digits");
                out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
                rest = &tail[1 + digits..];
            }
            None => {
                out.push('\\');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}
