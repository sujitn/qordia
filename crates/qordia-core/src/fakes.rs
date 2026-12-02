//! Deterministic fakes for the `Clock` and `IdGen` ports, for tests in any crate.
//!
//! Enable with `qordia-core = { workspace = true, features = ["fakes"] }` under
//! `[dev-dependencies]`. The one exception is `qordia-adapter-wasm`, the agent for app tests,
//! which uses [`SequentialIdGen`] so test output is predictable.

use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;

use crate::clock::{Clock, Timestamp};
use crate::id_gen::IdGen;

/// A clock that only moves when told to.
#[derive(Debug)]
pub struct FakeClock {
    now: AtomicU64,
}

impl FakeClock {
    /// A clock stopped at `start`.
    #[must_use]
    pub const fn new(start: Timestamp) -> Self {
        Self {
            now: AtomicU64::new(start.as_millis()),
        }
    }

    /// Jumps to `time`, forwards or backwards.
    pub fn set(&self, time: Timestamp) {
        self.now.store(time.as_millis(), Ordering::SeqCst);
    }

    /// Moves forward by `duration`, saturating at the largest timestamp, and returns the
    /// new time. One atomic update, so concurrent advances are never lost.
    pub fn advance(&self, duration: Duration) -> Timestamp {
        let step = |millis: u64| {
            Timestamp::from_millis(millis)
                .checked_add(duration)
                .map_or(u64::MAX, Timestamp::as_millis)
        };
        let previous = self.now.update(Ordering::SeqCst, Ordering::SeqCst, step);
        Timestamp::from_millis(step(previous))
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_millis(self.now.load(Ordering::SeqCst))
    }
}

/// An id source that counts up from 1, so generated ids are predictable.
#[derive(Debug)]
pub struct SequentialIdGen {
    next: AtomicU64,
}

impl SequentialIdGen {
    /// Counts from 1.
    #[must_use]
    pub const fn new() -> Self {
        Self::starting_at(1)
    }

    /// Counts from `first`, wrapping after `u64::MAX`.
    #[must_use]
    pub const fn starting_at(first: u64) -> Self {
        Self {
            next: AtomicU64::new(first),
        }
    }
}

impl Default for SequentialIdGen {
    fn default() -> Self {
        Self::new()
    }
}

impl IdGen for SequentialIdGen {
    fn next_u128(&self) -> u128 {
        u128::from(self.next.fetch_add(1, Ordering::SeqCst))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_clock_moves_only_when_told() {
        let clock = FakeClock::new(Timestamp::from_millis(100));
        assert_eq!(clock.now(), Timestamp::from_millis(100));
        assert_eq!(
            clock.advance(Duration::from_millis(50)),
            Timestamp::from_millis(150)
        );
        clock.set(Timestamp::EPOCH);
        assert_eq!(clock.now(), Timestamp::EPOCH);
        clock.set(Timestamp::from_millis(u64::MAX - 1));
        assert_eq!(
            clock.advance(Duration::from_secs(1)),
            Timestamp::from_millis(u64::MAX)
        );
    }

    #[test]
    fn concurrent_advances_are_never_lost() {
        let clock = FakeClock::new(Timestamp::EPOCH);
        // Miri explores thread interleavings step by step, so it gets fewer rounds.
        let rounds: u64 = if cfg!(miri) { 50 } else { 1000 };
        let worker = || {
            for _ in 0..rounds {
                clock.advance(Duration::from_millis(1));
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(worker);
            }
        });
        assert_eq!(clock.now(), Timestamp::from_millis(8 * rounds));
    }

    #[test]
    fn sequential_ids_count_up() {
        let ids = SequentialIdGen::default();
        assert_eq!(ids.next_u128(), 1);
        assert_eq!(ids.next_u128(), 2);
    }
}
