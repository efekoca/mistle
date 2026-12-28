//! When to try again after something failed.

use std::sync::LazyLock;
use std::time::Instant;

/// Monotonic nanoseconds, for a [`RetryBackoff`] whose owner has no clock of its own.
pub fn now_ns() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_nanos() as u64
}

/// Waits that double with every failure in a row.
///
/// Timestamps are monotonic nanoseconds, all from the same clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryBackoff {
    initial_ns: u64,
    max_ns: u64,
    failures: u32,
    next_retry_ns: Option<u64>,
}

impl RetryBackoff {
    /// For what the system refuses while it is short of memory.
    pub const REFUSED: Self = Self::new(2_000_000_000, 60_000_000_000);

    pub const fn new(initial_ns: u64, max_ns: u64) -> Self {
        Self {
            initial_ns,
            max_ns,
            failures: 0,
            next_retry_ns: None,
        }
    }

    pub const fn failures(&self) -> u32 {
        self.failures
    }

    pub const fn next_retry_ns(&self) -> Option<u64> {
        self.next_retry_ns
    }

    /// Backoff delay (ns) for `failure_index` (`0` = first failure): `initial * 2^index`, capped
    /// at `max_ns`.
    pub const fn delay_for(&self, failure_index: u32) -> u64 {
        let shift = if failure_index < 63 {
            failure_index
        } else {
            63
        };
        let delay = self.initial_ns.saturating_mul(1u64 << shift);
        if delay > self.max_ns {
            self.max_ns
        } else {
            delay
        }
    }

    /// Whether an attempt is due at monotonic `now_ns` (always `true` before the first failure).
    pub const fn is_due(&self, now_ns: u64) -> bool {
        match self.next_retry_ns {
            None => true,
            Some(deadline) => now_ns >= deadline,
        }
    }

    /// Forgets the failures once the attempt after the last one has held for `steady_ns`.
    pub fn record_success(&mut self, now_ns: u64, steady_ns: u64) {
        let since = |due| now_ns.saturating_sub(due);
        if self
            .next_retry_ns
            .is_some_and(|due| since(due) >= steady_ns)
        {
            self.reset();
        }
    }

    /// Records a failed attempt at `now_ns`, schedules the next retry, and returns the delay (ns).
    pub fn record_failure(&mut self, now_ns: u64) -> u64 {
        let delay = self.delay_for(self.failures);
        self.failures = self.failures.saturating_add(1);
        self.next_retry_ns = Some(now_ns.saturating_add(delay));
        delay
    }

    /// Clears accumulated failures after a successful attempt.
    pub fn reset(&mut self) {
        self.failures = 0;
        self.next_retry_ns = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_forgotten_only_after_a_steady_time() {
        let mut backoff = RetryBackoff::new(1, 30);
        backoff.record_success(100, 10);
        assert_eq!(backoff, RetryBackoff::new(1, 30));
        // Every new attempt works for a moment and then fails, so the wait still grows.
        for (now, wait) in [(100, 1), (105, 2), (112, 4)] {
            backoff.record_success(now, 10);
            assert_eq!(backoff.record_failure(now), wait);
        }
        backoff.record_success(125, 10);
        assert_eq!(backoff.failures(), 3);
        backoff.record_success(126, 10);
        assert_eq!(backoff.failures(), 0);
    }

    #[test]
    fn waits_double_cap_reset_and_saturate() {
        const SECOND: u64 = 1_000_000_000;
        let fresh = RetryBackoff::new(SECOND, 30 * SECOND);
        let mut backoff = fresh;
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.next_retry_ns(), None);
        assert!(backoff.is_due(0));

        // 1 s, 2 s, 4 s, 8 s, 16 s, 30 s (capped), 30 s...
        let expected_secs = [1, 2, 4, 8, 16, 30, 30, 30];
        let mut now = 10 * SECOND;
        for (i, &secs) in expected_secs.iter().enumerate() {
            let expected_ns = secs * SECOND;
            assert_eq!(backoff.delay_for(i as u32), expected_ns);
            assert_eq!(backoff.record_failure(now), expected_ns);
            assert_eq!(backoff.failures(), (i + 1) as u32);
            let deadline = now + expected_ns;
            assert_eq!(backoff.next_retry_ns(), Some(deadline));
            assert!(!backoff.is_due(deadline - 1));
            assert!(backoff.is_due(deadline));
            now = deadline;
        }

        // Huge failure count and near-u64::MAX timestamps never overflow.
        assert_eq!(backoff.delay_for(u32::MAX), 30 * SECOND);
        let mut near_max = fresh;
        near_max.record_failure(u64::MAX - 5);
        assert_eq!(near_max.next_retry_ns(), Some(u64::MAX));
        assert!(near_max.is_due(u64::MAX));

        // Reset returns to immediate retry and 1 s initial delay.
        backoff.reset();
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.next_retry_ns(), None);
        assert!(backoff.is_due(0));
        assert_eq!(backoff.record_failure(500), SECOND);
    }
}
