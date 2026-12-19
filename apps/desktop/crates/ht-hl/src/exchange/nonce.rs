use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use ht_core::signing::Address;

/// Hyperliquid nonces: the time in ms, but never repeated or lower for the same signer, even when
/// two actions are signed in the same millisecond or the clock steps back.
#[derive(Debug, Default)]
pub struct NonceSource {
    last: Mutex<HashMap<Address, u64>>,
}

impl NonceSource {
    pub fn next(&self, signer: &Address) -> u64 {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64);
        self.next_at(signer, now_ms)
    }

    /// `max(now_ms, last + 1)` for this signer.
    pub fn next_at(&self, signer: &Address, now_ms: u64) -> u64 {
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let previous = last.entry(*signer).or_default();
        let nonce = now_ms.max(*previous + 1);
        *previous = nonce;
        nonce
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn signer(byte: u8) -> Address {
        Address::from_bytes([byte; 20])
    }

    #[test]
    fn follows_the_clock_and_never_repeats() {
        let nonces = NonceSource::default();
        let a = signer(1);
        assert_eq!(nonces.next_at(&a, 1_000), 1_000);
        assert_eq!(nonces.next_at(&a, 1_000), 1_001, "same millisecond");
        assert_eq!(nonces.next_at(&a, 900), 1_002, "clock stepped back");
        assert_eq!(nonces.next_at(&a, 5_000), 5_000, "clock moved on");
        assert_eq!(
            nonces.next_at(&signer(2), 900),
            900,
            "each signer has its own"
        );
    }

    #[test]
    fn stays_strictly_increasing_across_threads() {
        const THREADS: u64 = 8;
        const PER_THREAD: u64 = 2_000;
        let nonces = Arc::new(NonceSource::default());
        let a = signer(1);
        let handles: Vec<_> = (0..THREADS)
            .map(|thread| {
                let nonces = nonces.clone();
                std::thread::spawn(move || {
                    // A clock that runs backwards and stalls, so only `last + 1` keeps order.
                    (0..PER_THREAD)
                        .map(|i| nonces.next_at(&a, 10_000 - (i + thread) % 50))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let per_thread: Vec<Vec<u64>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for sequence in &per_thread {
            assert!(sequence.windows(2).all(|pair| pair[0] < pair[1]));
        }
        let mut all: Vec<u64> = per_thread.into_iter().flatten().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(
            all.len() as u64,
            THREADS * PER_THREAD,
            "no nonce handed out twice"
        );
        assert!(all[0] >= 9_950);
    }
}
