//! Reliability policy mirrored from `packages/hl-react/src/internal/websocket/reliability.ts`
//! (pinned by `tests/policy_parity.rs`) and the web SDK's keep-alive defaults.

use std::time::{Duration, Instant};

use super::ConnectionState;

pub const STALE_CHECK_INTERVAL: Duration = Duration::from_millis(1_000);
pub const DEFAULT_STALE_THRESHOLD: Duration = Duration::from_millis(30_000);
pub const MAX_TRACKED_KEYS: usize = 800;
pub const DEFAULT_PAYLOAD_LIMIT_BYTES: usize = 256 * 1024;

/// `@nktkas/hyperliquid` `WebSocketKeepAlive` defaults: ping every 30 s, reconnect when a pong takes over 10 s.
pub const PING_INTERVAL: Duration = Duration::from_secs(30);
pub const PONG_TIMEOUT: Duration = Duration::from_secs(10);
/// `connectionTimeout` the web app passes to the SDK's reconnecting socket.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// `None` never goes stale.
pub const STALE_THRESHOLDS: &[(&str, Option<Duration>)] = &[
    ("l2Book", Some(Duration::from_millis(20_000))),
    ("trades", None),
    ("allMids", Some(Duration::from_millis(20_000))),
    ("candle", None),
    ("activeAssetCtx", Some(Duration::from_millis(10_000))),
    ("activeAssetData", Some(Duration::from_millis(20_000))),
    ("allDexsAssetCtxs", Some(Duration::from_millis(60_000))),
    ("spotAssetCtxs", Some(Duration::from_millis(60_000))),
    ("assetCtxs", Some(Duration::from_millis(20_000))),
    ("orderUpdates", None),
    ("userFills", None),
    ("userFundings", None),
    ("userHistoricalOrders", None),
    ("webData2", Some(Duration::from_millis(60_000))),
    ("webData3", Some(Duration::from_millis(60_000))),
    (
        "allDexsClearinghouseState",
        Some(Duration::from_millis(60_000)),
    ),
];

/// Caps on the raw frame size. The web caps an estimate of the decoded object instead.
pub const PAYLOAD_LIMITS: &[(&str, usize)] = &[
    ("l2Book", 1024 * 1024),
    ("allMids", 512 * 1024),
    ("allDexsAssetCtxs", 512 * 1024),
    ("spotAssetCtxs", 1024 * 1024),
    ("assetCtxs", 512 * 1024),
    ("allDexsClearinghouseState", 1024 * 1024),
    ("openOrders", 3 * 1024 * 1024),
    ("trades", 384 * 1024),
];

pub fn stale_threshold(method: &str) -> Option<Duration> {
    STALE_THRESHOLDS
        .iter()
        .find(|(name, _)| *name == method)
        .map_or(Some(DEFAULT_STALE_THRESHOLD), |(_, threshold)| *threshold)
}

pub fn payload_limit_bytes(method: &str) -> usize {
    PAYLOAD_LIMITS
        .iter()
        .find(|(name, _)| *name == method)
        .map_or(DEFAULT_PAYLOAD_LIMIT_BYTES, |(_, limit)| *limit)
}

/// A subscription is stale once it has had data and then none for longer than its threshold.
pub(crate) fn is_stale(
    last_message: Option<Instant>,
    threshold: Option<Duration>,
    now: Instant,
) -> bool {
    match (last_message, threshold) {
        (Some(last), Some(threshold)) => now.saturating_duration_since(last) > threshold,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconnectPolicy {
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub max_attempts_before_cooldown: u32,
    pub cooldown: Duration,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            base_delay: Duration::from_millis(250),
            max_delay: Duration::from_millis(5_000),
            max_attempts_before_cooldown: 20,
            cooldown: Duration::from_millis(30_000),
        }
    }
}

impl ReconnectPolicy {
    /// `getReconnectDelayMs`: doubling from the base, capped, plus up to 20% jitter. `jitter` is in `[0, 1)`.
    pub fn delay(&self, attempt: u32, jitter: f64) -> Duration {
        let exponent = attempt.saturating_sub(1).min(31);
        let base = self
            .base_delay
            .saturating_mul(1 << exponent)
            .min(self.max_delay);
        let base_ms = base.as_millis() as f64;
        Duration::from_millis((base_ms + base_ms * 0.2 * jitter).round() as u64)
    }
}

/// Failed connection attempts since the last healthy connection.
#[derive(Debug, Clone, Default)]
pub struct Backoff {
    policy: ReconnectPolicy,
    attempt: u32,
}

impl Backoff {
    pub fn new(policy: ReconnectPolicy) -> Self {
        Self { policy, attempt: 0 }
    }

    /// The state to wait in after a failure at `now`. Past the attempt limit it cools down and starts over.
    pub fn fail(&mut self, now: Instant, jitter: f64) -> ConnectionState {
        self.attempt += 1;
        if self.attempt > self.policy.max_attempts_before_cooldown {
            self.attempt = 0;
            return ConnectionState::Cooldown {
                until: now + self.policy.cooldown,
            };
        }
        ConnectionState::Backoff {
            attempt: self.attempt,
            until: now + self.policy.delay(self.attempt, jitter),
        }
    }

    /// The server answered on the current connection.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn delays_double_from_250ms_and_cap_at_5s() {
        let policy = ReconnectPolicy::default();
        let delays: Vec<u64> = (1..=8)
            .map(|attempt| policy.delay(attempt, 0.0).as_millis() as u64)
            .collect();
        assert_eq!(delays, [250, 500, 1_000, 2_000, 4_000, 5_000, 5_000, 5_000]);
    }

    #[test]
    fn jitter_adds_at_most_20_percent() {
        let policy = ReconnectPolicy::default();
        assert_eq!(policy.delay(1, 0.5), ms(275));
        assert_eq!(policy.delay(3, 0.999_999), ms(1_200));
        for attempt in 1..=20 {
            for _ in 0..200 {
                let delay = policy.delay(attempt, fastrand::f64());
                let floor = policy.delay(attempt, 0.0);
                assert!(
                    delay >= floor && delay <= floor + floor / 5,
                    "attempt {attempt}: {delay:?}"
                );
            }
        }
    }

    #[test]
    fn twenty_backoffs_then_a_30s_cooldown_then_starts_over() {
        let now = Instant::now();
        let mut backoff = Backoff::new(ReconnectPolicy::default());
        for attempt in 1..=20 {
            let expected = ReconnectPolicy::default().delay(attempt, 0.0);
            assert_eq!(
                backoff.fail(now, 0.0),
                ConnectionState::Backoff {
                    attempt,
                    until: now + expected
                }
            );
        }
        assert_eq!(
            backoff.fail(now, 0.0),
            ConnectionState::Cooldown {
                until: now + ms(30_000)
            }
        );
        let later = now + ms(30_000);
        assert_eq!(
            backoff.fail(later, 0.0),
            ConnectionState::Backoff {
                attempt: 1,
                until: later + ms(250)
            }
        );
    }

    #[test]
    fn a_healthy_connection_resets_the_attempt_count() {
        let now = Instant::now();
        let mut backoff = Backoff::new(ReconnectPolicy::default());
        for _ in 0..5 {
            backoff.fail(now, 0.0);
        }
        backoff.reset();
        assert_eq!(
            backoff.fail(now, 0.0),
            ConnectionState::Backoff {
                attempt: 1,
                until: now + ms(250)
            }
        );
    }

    #[test]
    fn staleness_needs_data_first_and_a_finite_threshold() {
        let start = Instant::now();
        let threshold = stale_threshold("l2Book");
        assert_eq!(threshold, Some(ms(20_000)));
        assert!(
            !is_stale(None, threshold, start + ms(60_000)),
            "never had data is not stale"
        );
        assert!(!is_stale(Some(start), threshold, start + ms(20_000)));
        assert!(is_stale(Some(start), threshold, start + ms(20_001)));
        assert!(!is_stale(
            Some(start),
            stale_threshold("trades"),
            start + ms(3_600_000)
        ));
        assert_eq!(
            stale_threshold("somethingNew"),
            Some(DEFAULT_STALE_THRESHOLD)
        );
    }

    #[test]
    fn payload_limits_fall_back_to_256kib() {
        assert_eq!(payload_limit_bytes("l2Book"), 1024 * 1024);
        assert_eq!(payload_limit_bytes("candle"), 256 * 1024);
    }
}
