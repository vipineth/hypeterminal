//! Outcome coin names and side labels. Port of `apps/terminal/src/domain/market/outcome-coin.ts`.

use super::event::{OutcomeEvent, TEMPLATE_PREFIX, parse_outcome_description};
use crate::wire::OutcomeSpec;

/// Outcomes encode each side as `10 * outcome + side`.
pub const OUTCOME_SIDE_SLOTS: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeCoin {
    /// `+<encoding>`: the side's spot token.
    Active {
        encoding: u64,
        outcome: u64,
        side: u64,
    },
    /// `o<outcome>`: a settled outcome.
    Settled { outcome: u64 },
    /// `#<encoding>`: the side's order book.
    Book {
        encoding: u64,
        outcome: u64,
        side: u64,
    },
}

impl OutcomeCoin {
    pub fn outcome(self) -> u64 {
        match self {
            Self::Active { outcome, .. }
            | Self::Settled { outcome }
            | Self::Book { outcome, .. } => outcome,
        }
    }
}

/// `^([+#o])(\d+)$`. Digit runs too long for a `u64` are rejected.
pub fn parse_outcome_coin(coin: &str) -> Option<OutcomeCoin> {
    let mut chars = coin.chars();
    let prefix = chars.next()?;
    let digits = chars.as_str();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok()?;
    let slots = u64::from(OUTCOME_SIDE_SLOTS);
    let (outcome, side) = (n / slots, n % slots);
    match prefix {
        'o' => Some(OutcomeCoin::Settled { outcome: n }),
        '+' => Some(OutcomeCoin::Active {
            encoding: n,
            outcome,
            side,
        }),
        '#' => Some(OutcomeCoin::Book {
            encoding: n,
            outcome,
            side,
        }),
        _ => None,
    }
}

/// The display name of one side: a template side name filled from the description, or the
/// event's participant for that side when the template cannot be filled.
pub fn outcome_side_name(spec: &OutcomeSpec, event: &OutcomeEvent, side: usize) -> Option<String> {
    let raw = spec
        .side_specs
        .get(side)
        .map(|side| side.name.as_str())
        .filter(|raw| !raw.is_empty())?;
    let name = raw.strip_prefix(TEMPLATE_PREFIX).unwrap_or(raw);
    let placeholders = placeholders(name);
    if placeholders.is_empty() {
        return Some(name.to_owned());
    }
    let fields = parse_outcome_description(&spec.description);
    if placeholders.iter().all(|(_, key)| fields.contains_key(key)) {
        let mut filled = String::with_capacity(name.len());
        let mut rest = 0;
        for (range, key) in placeholders {
            filled.push_str(&name[rest..range.start]);
            filled.push_str(fields[key]);
            rest = range.end;
        }
        filled.push_str(&name[rest..]);
        return Some(filled);
    }
    event
        .participants()
        .and_then(|participants| participants.get(side))
        .cloned()
}

/// Every `{word}` in `name`, left to right, with `word` matching `\w+` (ASCII).
fn placeholders(name: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let bytes = name.as_bytes();
    let mut found = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if bytes[start] == b'{' {
            let key_len = bytes[start + 1..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                .count();
            let close = start + 1 + key_len;
            if key_len > 0 && bytes.get(close) == Some(&b'}') {
                found.push((start..close + 1, &name[start + 1..close]));
                start = close + 1;
                continue;
            }
        }
        start += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_coin_prefixes() {
        assert_eq!(
            parse_outcome_coin("#123"),
            Some(OutcomeCoin::Book {
                encoding: 123,
                outcome: 12,
                side: 3
            })
        );
        assert_eq!(
            parse_outcome_coin("+5"),
            Some(OutcomeCoin::Active {
                encoding: 5,
                outcome: 0,
                side: 5
            })
        );
        assert_eq!(
            parse_outcome_coin("o42"),
            Some(OutcomeCoin::Settled { outcome: 42 })
        );
        for coin in ["#", "#-1", "#1.5", "# 1", "BTC", "", "x1", "#٣"] {
            assert_eq!(parse_outcome_coin(coin), None, "{coin}");
        }
    }

    #[test]
    fn finds_placeholders_like_the_js_regex() {
        let keys = |name| {
            placeholders(name)
                .into_iter()
                .map(|(_, key)| key)
                .collect::<Vec<_>>()
        };
        assert_eq!(keys("{a} vs {b_2}"), ["a", "b_2"]);
        assert_eq!(keys("{{a}}"), ["a"]);
        assert_eq!(keys("{} {a b} {é}"), Vec::<&str>::new());
    }
}
