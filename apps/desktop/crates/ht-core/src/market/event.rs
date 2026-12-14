//! Outcome descriptions (`key:value|key:value`) parsed into typed events.
//! Port of `apps/terminal/src/domain/market/outcome-description.ts`.

use std::collections::HashMap;

use serde::Serialize;

use super::js;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum OutcomeEvent {
    Price {
        condition: PriceCondition,
        underlying: String,
        target: String,
        expiry: String,
    },
    PriceBucket {
        underlying: String,
        thresholds: Vec<String>,
        expiry: String,
    },
    PriceRange {
        underlying: String,
        lower: Option<String>,
        upper: Option<String>,
        expiry: String,
    },
    Contest {
        competition: Option<String>,
        participants: [String; 2],
        scheduled_start: Option<String>,
        deadline: Option<String>,
    },
    Spread {
        participants: [String; 2],
        spread: String,
        scheduled_start: Option<String>,
    },
    Total {
        participants: [String; 2],
        line: String,
        scheduled_start: Option<String>,
    },
    Scalar {
        subject: String,
        low: String,
        high: String,
        scheduled_start: Option<String>,
    },
    Participant {
        participant: String,
    },
    Draw,
    Other,
    Fallback,
    Tournament {
        competition: String,
        season: Option<String>,
        deadline: Option<String>,
    },
    IpoMarketCap {
        company: String,
        threshold_b: String,
        deadline: Option<String>,
    },
    RateDecision {
        institution: String,
        label: String,
        scheduled: Option<String>,
        deadline: Option<String>,
    },
    RateMove {
        #[serde(rename = "move")]
        direction: RateMove,
    },
    Executive {
        company: String,
        role: String,
        deadline: Option<String>,
    },
    Award {
        award: String,
        period: Option<String>,
        deadline: Option<String>,
    },
    Unknown {
        name: String,
        description: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PriceCondition {
    Above,
    Touch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RateMove {
    Decrease,
    Increase,
    NoChange,
}

impl OutcomeEvent {
    /// The two sides of a head-to-head event, if it has them.
    pub fn participants(&self) -> Option<&[String; 2]> {
        match self {
            Self::Contest { participants, .. }
            | Self::Spread { participants, .. }
            | Self::Total { participants, .. } => Some(participants),
            _ => None,
        }
    }
}

pub(crate) const TEMPLATE_PREFIX: &str = "template:";

/// `key:value|key:value`, values trimmed, later keys win. Parts without a key are skipped.
pub fn parse_outcome_description(description: &str) -> HashMap<&str, &str> {
    description
        .split('|')
        .filter_map(|part| match part.find(':') {
            Some(colon) if colon > 0 => Some((&part[..colon], js::trim(&part[colon + 1..]))),
            _ => None,
        })
        .collect()
}

/// Parses an outcome or question. A question's `priceBucket` event turns an outcome's `index`
/// into its price range.
pub fn parse_outcome_event(
    name: &str,
    description: &str,
    question: Option<&OutcomeEvent>,
) -> OutcomeEvent {
    let fields = Fields(parse_outcome_description(description));
    if let Some(OutcomeEvent::PriceBucket {
        underlying,
        thresholds,
        expiry,
    }) = question
        && let Some(range) = price_range(underlying, thresholds, expiry, fields.raw("index"))
    {
        return range;
    }
    parse_template(&template_key(name, &fields), &fields).unwrap_or_else(|| OutcomeEvent::Unknown {
        name: name.to_owned(),
        description: description.to_owned(),
    })
}

struct Fields<'a>(HashMap<&'a str, &'a str>);

impl Fields<'_> {
    fn raw(&self, key: &str) -> Option<&str> {
        self.0.get(key).copied()
    }

    /// A required field: missing or empty both count as absent.
    fn req(&self, key: &str) -> Option<String> {
        self.raw(key)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    }

    /// An optional field: an empty value is kept.
    fn opt(&self, key: &str) -> Option<String> {
        self.raw(key).map(str::to_owned)
    }

    fn pair(&self, a: &str, b: &str) -> Option<[String; 2]> {
        Some([self.req(a)?, self.req(b)?])
    }
}

fn template_key(name: &str, fields: &Fields) -> String {
    if let Some(template) = name.strip_prefix(TEMPLATE_PREFIX) {
        return template
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_owned();
    }
    match fields.req("class") {
        Some(class) => format!("class:{class}"),
        None => name.to_owned(),
    }
}

fn price_range(
    underlying: &str,
    thresholds: &[String],
    expiry: &str,
    index: Option<&str>,
) -> Option<OutcomeEvent> {
    let position = js::number(index?);
    if position.fract() != 0.0
        || !position.is_finite()
        || position < 0.0
        || position > thresholds.len() as f64
    {
        return None;
    }
    let position = position as usize;
    Some(OutcomeEvent::PriceRange {
        underlying: underlying.to_owned(),
        lower: position
            .checked_sub(1)
            .and_then(|lower| thresholds.get(lower))
            .cloned(),
        upper: thresholds.get(position).cloned(),
        expiry: expiry.to_owned(),
    })
}

fn price(
    condition: PriceCondition,
    fields: &Fields,
    underlying: &str,
    target: &str,
    expiry: &str,
) -> Option<OutcomeEvent> {
    Some(OutcomeEvent::Price {
        condition,
        underlying: fields.req(underlying)?,
        target: fields.req(target)?,
        expiry: fields.req(expiry)?,
    })
}

fn participant(fields: &Fields, key: &str) -> Option<OutcomeEvent> {
    Some(OutcomeEvent::Participant {
        participant: fields.req(key)?,
    })
}

fn contest(fields: &Fields) -> Option<OutcomeEvent> {
    Some(OutcomeEvent::Contest {
        participants: fields.pair("participantA", "participantB")?,
        competition: fields.opt("competition"),
        scheduled_start: fields.opt("scheduledStart"),
        deadline: fields.opt("resolutionDeadline"),
    })
}

fn scalar_price(fields: &Fields) -> Option<OutcomeEvent> {
    Some(OutcomeEvent::PriceRange {
        underlying: fields.req("perp")?,
        lower: Some(fields.req("low")?),
        upper: Some(fields.req("high")?),
        expiry: fields.req("time")?,
    })
}

fn parse_template(key: &str, f: &Fields) -> Option<OutcomeEvent> {
    use PriceCondition::{Above, Touch};
    match key {
        "binaryPrice" => price(Above, f, "perp", "threshold", "time"),
        "binaryPriceExternal" => price(Above, f, "shortName", "threshold", "time"),
        "priceTouch" => price(Touch, f, "perp", "target", "time"),
        "scalarPrice" | "scalePrice" => scalar_price(f),
        "class:priceBinary" => price(Above, f, "underlying", "targetPrice", "expiry"),
        "class:priceBucket" => Some(OutcomeEvent::PriceBucket {
            underlying: f.req("underlying")?,
            thresholds: f
                .req("priceThresholds")?
                .split(',')
                .map(str::to_owned)
                .collect(),
            expiry: f.req("expiry")?,
        }),
        "sportsContestWinner" | "sportsContestResult" => contest(f),
        "aiModelHeadToHead" => Some(OutcomeEvent::Contest {
            participants: f.pair("modelA", "modelB")?,
            competition: None,
            scheduled_start: f.opt("dateTime"),
            deadline: None,
        }),
        "sportsSpread" => Some(OutcomeEvent::Spread {
            participants: f.pair("participantA", "participantB")?,
            spread: f.req("spread")?,
            scheduled_start: f.opt("scheduledStart"),
        }),
        "sportsTotal" => Some(OutcomeEvent::Total {
            participants: f.pair("participantA", "participantB")?,
            line: f.req("line")?,
            scheduled_start: f.opt("scheduledStart"),
        }),
        "sportsScalarMarket" => Some(OutcomeEvent::Scalar {
            subject: f
                .opt("event")
                .or_else(|| f.opt("measure"))
                .filter(|subject| !subject.is_empty())?,
            low: f.req("low")?,
            high: f.req("high")?,
            scheduled_start: f.opt("scheduledStart"),
        }),
        "sportsContestParticipant" | "sportsTournamentParticipant" => participant(f, "participant"),
        "companyNextExecutivePerson" => participant(f, "person"),
        "awardCandidate" => participant(f, "candidate"),
        "sportsContestDraw" => Some(OutcomeEvent::Draw),
        "sportsTournamentWinner" => Some(OutcomeEvent::Tournament {
            competition: f.req("competition")?,
            season: f.opt("season"),
            deadline: f.opt("resolutionDeadline"),
        }),
        "companyIpoFirstDayMarketCap" => Some(OutcomeEvent::IpoMarketCap {
            company: f.req("company")?,
            threshold_b: f.req("marketCapThresholdB")?,
            deadline: f.opt("listingDeadline"),
        }),
        "companyNextExecutive" => Some(OutcomeEvent::Executive {
            company: f.req("company")?,
            role: f.req("role")?,
            deadline: f.opt("deadline"),
        }),
        "awardWinner" => Some(OutcomeEvent::Award {
            award: f.req("award")?,
            period: f.opt("period"),
            deadline: f.opt("resolutionDeadline"),
        }),
        "policyRateDecision" => Some(OutcomeEvent::RateDecision {
            institution: f.req("institution")?,
            label: f.req("decisionLabel")?,
            scheduled: f.opt("scheduledDecision"),
            deadline: f.opt("decisionDeadline"),
        }),
        "policyRateDecrease" => Some(OutcomeEvent::RateMove {
            direction: RateMove::Decrease,
        }),
        "policyRateIncrease" => Some(OutcomeEvent::RateMove {
            direction: RateMove::Increase,
        }),
        "policyRateNoChange" => Some(OutcomeEvent::RateMove {
            direction: RateMove::NoChange,
        }),
        "companyNextExecutiveOther" | "awardOther" => Some(OutcomeEvent::Other),
        "template fallback" | "Recurring Fallback" | "Fallback" => Some(OutcomeEvent::Fallback),
        _ => None,
    }
}
