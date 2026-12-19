//! Display labels for outcome holdings. Port of `getOutcomeLabel` and `labelOutcome` in
//! `apps/terminal/src/lib/trade/outcome-label.ts` with the English source strings, plus
//! `indexOutcomeMeta`, `toSettledOutcomeInfo` and `parseOutcomeTime` from
//! `domain/market/outcome-coin.ts`.

use std::collections::HashMap;

use serde::Serialize;

use crate::market::{
    OutcomeCoin, OutcomeEvent, PriceCondition, RateMove, outcome_side_name, parse_outcome_event,
};
use crate::wire::{OutcomeMeta, OutcomeSpec};
use crate::wire_account::SettledOutcome;

const TEMPLATE_PREFIX: &str = "template:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutcomeQuestionSpec {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutcomeInfo {
    pub spec: OutcomeSpec,
    pub question: Option<OutcomeQuestionSpec>,
    pub settled: bool,
}

/// Outcome id to what the app knows about it.
pub type OutcomeInfos = HashMap<u64, OutcomeInfo>;

pub fn index_outcome_meta(meta: &OutcomeMeta) -> OutcomeInfos {
    let mut question_of: HashMap<u32, OutcomeQuestionSpec> = HashMap::new();
    for question in &meta.questions {
        for &outcome in question
            .named_outcomes
            .iter()
            .chain([&question.fallback_outcome])
        {
            question_of.insert(
                outcome,
                OutcomeQuestionSpec {
                    name: question.name.clone(),
                    description: question.description.clone(),
                },
            );
        }
    }
    meta.outcomes
        .iter()
        .map(|spec| {
            let info = OutcomeInfo {
                spec: spec.clone(),
                question: question_of.get(&spec.outcome).cloned(),
                settled: false,
            };
            (u64::from(spec.outcome), info)
        })
        .collect()
}

pub fn to_settled_outcome_info(settled: &SettledOutcome) -> OutcomeInfo {
    OutcomeInfo {
        spec: settled.spec.clone(),
        question: settled
            .question
            .as_ref()
            .map(|question| OutcomeQuestionSpec {
                name: question.name.clone(),
                description: question.description.clone(),
            }),
        settled: true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OutcomeTimeRole {
    Event,
    ListingDeadline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct OutcomeTime {
    /// Milliseconds since the epoch, UTC.
    pub at: i64,
    pub role: OutcomeTimeRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutcomeLabel {
    pub title: String,
    pub side: Option<String>,
    pub context: Option<String>,
    pub time: Option<OutcomeTime>,
}

struct EventSummary {
    name: Option<String>,
    context: Option<String>,
    time: Option<String>,
    role: Option<OutcomeTimeRole>,
}

impl EventSummary {
    fn new(name: Option<String>, context: Option<String>, time: Option<&String>) -> Self {
        Self {
            name,
            context,
            time: time.cloned(),
            role: None,
        }
    }
}

fn range_name(underlying: &str, lower: Option<&str>, upper: Option<&str>) -> String {
    let lower = lower.filter(|s| !s.is_empty());
    // A missing upper bound prints as JS does: "null".
    let upper_text = upper.unwrap_or("null");
    match (lower, upper.filter(|s| !s.is_empty())) {
        (Some(lower), _) if Some(lower) == upper => format!("{underlying} {lower}"),
        (Some(lower), Some(upper)) => format!("{underlying} {lower}–{upper}"),
        (Some(lower), None) => format!("{underlying} ≥ {lower}"),
        (None, _) => format!("{underlying} < {upper_text}"),
    }
}

/// `parts.filter(Boolean).join(separator) || null`.
fn join_present(parts: &[Option<&str>], separator: &str) -> Option<String> {
    let joined = parts
        .iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(separator);
    (!joined.is_empty()).then_some(joined)
}

fn summarize_event(event: &OutcomeEvent) -> EventSummary {
    match event {
        OutcomeEvent::Price {
            condition,
            underlying,
            target,
            expiry,
        } => {
            let name = match condition {
                PriceCondition::Touch => format!("{underlying} touches {target}"),
                PriceCondition::Above => format!("{underlying} ≥ {target}"),
            };
            EventSummary::new(Some(name), None, Some(expiry))
        }
        OutcomeEvent::PriceBucket {
            underlying, expiry, ..
        } => EventSummary::new(Some(underlying.clone()), None, Some(expiry)),
        OutcomeEvent::PriceRange {
            underlying,
            lower,
            upper,
            expiry,
        } => EventSummary::new(
            Some(range_name(underlying, lower.as_deref(), upper.as_deref())),
            None,
            Some(expiry),
        ),
        OutcomeEvent::Contest {
            competition,
            participants: [a, b],
            scheduled_start,
            ..
        } => EventSummary::new(
            Some(format!("{a} vs {b}")),
            competition.clone(),
            scheduled_start.as_ref(),
        ),
        OutcomeEvent::Spread {
            participants: [a, b],
            spread,
            scheduled_start,
        } => EventSummary::new(
            Some(format!("{a} {spread}")),
            Some(format!("{a} vs {b}")),
            scheduled_start.as_ref(),
        ),
        OutcomeEvent::Total {
            participants: [a, b],
            line,
            scheduled_start,
        } => EventSummary::new(
            Some(format!("Total {line}")),
            Some(format!("{a} vs {b}")),
            scheduled_start.as_ref(),
        ),
        OutcomeEvent::Scalar {
            subject,
            low,
            high,
            scheduled_start,
        } => EventSummary::new(
            Some(range_name(subject, Some(low), Some(high))),
            None,
            scheduled_start.as_ref(),
        ),
        OutcomeEvent::Participant { participant } => {
            EventSummary::new(Some(participant.clone()), None, None)
        }
        OutcomeEvent::Draw => EventSummary::new(Some("Draw".into()), None, None),
        OutcomeEvent::Other => EventSummary::new(Some("Other".into()), None, None),
        OutcomeEvent::Fallback => EventSummary::new(Some("None of these".into()), None, None),
        OutcomeEvent::Tournament {
            competition,
            season,
            deadline,
        } => EventSummary::new(
            join_present(&[Some(competition), season.as_deref()], " "),
            None,
            deadline.as_ref(),
        ),
        OutcomeEvent::IpoMarketCap {
            company,
            threshold_b,
            deadline,
        } => EventSummary {
            role: Some(OutcomeTimeRole::ListingDeadline),
            ..EventSummary::new(
                Some(format!("{company} first-day market cap ≥ {threshold_b}B")),
                None,
                deadline.as_ref(),
            )
        },
        OutcomeEvent::RateDecision {
            institution,
            label,
            scheduled,
            ..
        } => EventSummary::new(
            Some(format!("{institution}, {label}")),
            None,
            scheduled.as_ref(),
        ),
        OutcomeEvent::RateMove { direction } => {
            let name = match direction {
                RateMove::Increase => "Rate hike",
                RateMove::Decrease => "Rate cut",
                RateMove::NoChange => "No rate change",
            };
            EventSummary::new(Some(name.into()), None, None)
        }
        OutcomeEvent::Executive {
            company,
            role,
            deadline,
        } => EventSummary::new(Some(format!("{company} {role}")), None, deadline.as_ref()),
        OutcomeEvent::Award {
            award,
            period,
            deadline,
        } => EventSummary::new(
            join_present(&[Some(award), period.as_deref()], " "),
            None,
            deadline.as_ref(),
        ),
        OutcomeEvent::Unknown { name, .. } => EventSummary::new(
            (!name.starts_with(TEMPLATE_PREFIX)).then(|| name.clone()),
            None,
            None,
        ),
    }
}

/// `YYYYMMDD-HHMM` as `Date.UTC` reads it: fields overflow into the next unit and years 0 to
/// 99 mean 1900 to 1999.
pub fn parse_outcome_time(value: Option<&str>) -> Option<i64> {
    let value = value?;
    let bytes = value.as_bytes();
    let shape = bytes.len() == 13
        && bytes[8] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(at, b)| at == 8 || b.is_ascii_digit());
    if !shape {
        return None;
    }
    let digits = |range: std::ops::Range<usize>| value[range].parse::<i64>().ok();
    let (year, month, day) = (digits(0..4)?, digits(4..6)?, digits(6..8)?);
    let (hour, minute) = (digits(9..11)?, digits(11..13)?);
    let year = if (0..=99).contains(&year) {
        1900 + year
    } else {
        year
    };
    let month = month - 1;
    let year = year + month.div_euclid(12);
    let month = month.rem_euclid(12);
    let days = days_from_civil(year, month + 1, 1) + day - 1;
    Some(days * 86_400_000 + hour * 3_600_000 + minute * 60_000)
}

/// Days from 1970-01-01 to `year-month-day` in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn label_outcome(
    outcome: u64,
    event: &OutcomeEvent,
    question_event: Option<&OutcomeEvent>,
    side_name: Option<String>,
) -> OutcomeLabel {
    let own = summarize_event(event);
    let question = question_event.map(summarize_event);
    let timed = if own.time.as_deref().is_some_and(|time| !time.is_empty()) {
        Some(&own)
    } else {
        question.as_ref()
    };
    let at = parse_outcome_time(timed.and_then(|summary| summary.time.as_deref()));
    let context = match &question {
        Some(question) => join_present(
            &[question.name.as_deref(), question.context.as_deref()],
            ", ",
        ),
        None => own.context.clone(),
    };
    OutcomeLabel {
        title: own
            .name
            .clone()
            .unwrap_or_else(|| format!("Outcome {outcome}")),
        side: side_name,
        context,
        time: at.map(|at| OutcomeTime {
            at,
            role: timed
                .and_then(|summary| summary.role)
                .unwrap_or(OutcomeTimeRole::Event),
        }),
    }
}

/// Title, side, context and time of an outcome coin, or `None` when the outcome is unknown.
pub fn get_outcome_label(coin: OutcomeCoin, info: Option<&OutcomeInfo>) -> Option<OutcomeLabel> {
    let info = info?;
    let question_event = info
        .question
        .as_ref()
        .map(|question| parse_outcome_event(&question.name, &question.description, None));
    let event = parse_outcome_event(
        &info.spec.name,
        &info.spec.description,
        question_event.as_ref(),
    );
    let side_name = match coin {
        OutcomeCoin::Settled { .. } => None,
        OutcomeCoin::Active { side, .. } | OutcomeCoin::Book { side, .. } => {
            outcome_side_name(&info.spec, &event, side as usize)
        }
    };
    Some(label_outcome(
        coin.outcome(),
        &event,
        question_event.as_ref(),
        side_name,
    ))
}

/// The catalog with settled outcomes laid over it, as `useOutcomeInfos` builds it.
pub fn with_settled_outcomes(mut infos: OutcomeInfos, settled: &[SettledOutcome]) -> OutcomeInfos {
    for outcome in settled {
        infos.insert(
            u64::from(outcome.spec.outcome),
            to_settled_outcome_info(outcome),
        );
    }
    infos
}
