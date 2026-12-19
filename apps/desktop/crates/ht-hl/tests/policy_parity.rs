//! The mirrored websocket policy equals the web's `WS_RELIABILITY_LIMITS`. Fails when either side drifts.

use std::collections::BTreeMap;
use std::time::Duration;

use ht_hl::ws::policy::{self, ReconnectPolicy};

fn reliability_ts() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../packages/hl-react/src/internal/websocket/reliability.ts"
    );
    std::fs::read_to_string(path).unwrap()
}

/// `key: value,` lines from `name: {` up to the first closing brace.
fn block(source: &str, name: &str) -> BTreeMap<String, String> {
    let start = source
        .find(&format!("{name}: {{"))
        .unwrap_or_else(|| panic!("no `{name}` block"));
    let body = &source[start..];
    let body = &body[..body.find('}').unwrap()];
    body.lines()
        .skip(1)
        .filter_map(|line| {
            let (key, value) = line.trim().trim_end_matches(',').split_once(": ")?;
            Some((key.to_owned(), value.to_owned()))
        })
        .filter(|(_, value)| !value.ends_with('{'))
        .collect()
}

/// `20_000`, `3 * 1024 * 1024`.
fn number(expression: &str) -> u64 {
    expression
        .split('*')
        .map(|factor| factor.trim().replace('_', "").parse::<u64>().unwrap())
        .product()
}

fn millis(entries: &BTreeMap<String, String>, key: &str) -> Duration {
    Duration::from_millis(number(&entries[key]))
}

#[test]
fn reconnect_policy_matches_the_web() {
    let source = reliability_ts();
    let reconnect = block(&source, "reconnect");
    let expected = ReconnectPolicy {
        base_delay: millis(&reconnect, "baseDelayMs"),
        max_delay: millis(&reconnect, "maxDelayMs"),
        max_attempts_before_cooldown: number(&reconnect["maxAttemptsBeforeCooldown"]) as u32,
        cooldown: millis(&reconnect, "cooldownMs"),
    };
    assert_eq!(ReconnectPolicy::default(), expected);
    assert!(
        source.contains("baseDelay * 0.2 * Math.random()"),
        "jitter formula changed on the web"
    );
}

#[test]
fn staleness_matches_the_web() {
    let source = reliability_ts();
    let staleness = block(&source, "staleness");
    assert_eq!(
        policy::STALE_CHECK_INTERVAL,
        millis(&staleness, "checkIntervalMs")
    );
    assert_eq!(
        policy::DEFAULT_STALE_THRESHOLD,
        millis(&staleness, "defaultThresholdMs")
    );

    let web: BTreeMap<String, Option<Duration>> = block(&source, "perMethodThresholdMs")
        .into_iter()
        .map(|(method, value)| {
            let threshold = (value != "NEVER_STALE").then(|| Duration::from_millis(number(&value)));
            (method, threshold)
        })
        .collect();
    let desktop: BTreeMap<String, Option<Duration>> = policy::STALE_THRESHOLDS
        .iter()
        .map(|(method, threshold)| (method.to_string(), *threshold))
        .collect();
    assert_eq!(desktop, web);

    // Methods with a typed feed resolve like the web, default included (`activeSpotAssetCtx`, `bbo`).
    let default = policy::DEFAULT_STALE_THRESHOLD;
    for method in [
        "allMids",
        "l2Book",
        "trades",
        "candle",
        "activeAssetCtx",
        "activeSpotAssetCtx",
        "allDexsAssetCtxs",
        "spotAssetCtxs",
        "bbo",
    ] {
        let expected = web.get(method).copied().unwrap_or(Some(default));
        assert_eq!(policy::stale_threshold(method), expected, "{method}");
    }
}

#[test]
fn payload_limits_and_key_cap_match_the_web() {
    let source = reliability_ts();
    assert_eq!(
        policy::DEFAULT_PAYLOAD_LIMIT_BYTES as u64,
        number(&block(&source, "payload")["defaultMaxBytes"])
    );
    let web: BTreeMap<String, u64> = block(&source, "perMethodMaxBytes")
        .into_iter()
        .map(|(method, value)| (method, number(&value)))
        .collect();
    let desktop: BTreeMap<String, u64> = policy::PAYLOAD_LIMITS
        .iter()
        .map(|(method, limit)| (method.to_string(), *limit as u64))
        .collect();
    assert_eq!(desktop, web);
    assert_eq!(
        policy::MAX_TRACKED_KEYS as u64,
        number(&block(&source, "subscriptions")["maxTrackedKeys"])
    );
}
