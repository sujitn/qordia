//! The `Clock` port and the timestamp it returns.

use core::time::Duration;

/// Wall-clock time in milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(u64);

impl Timestamp {
    /// The Unix epoch.
    pub const EPOCH: Self = Self(0);

    /// A timestamp `millis` milliseconds after the epoch.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// Milliseconds since the epoch.
    #[must_use]
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// `self + duration`, or `None` on overflow.
    #[must_use]
    pub fn checked_add(self, duration: Duration) -> Option<Self> {
        let millis = u64::try_from(duration.as_millis()).ok()?;
        self.0.checked_add(millis).map(Self)
    }

    /// Time elapsed since `earlier`, or zero if `earlier` is in the future.
    #[must_use]
    pub const fn saturating_since(self, earlier: Self) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
}

/// Where domain code gets the current time. Domain crates never read the system clock.
pub trait Clock: Send + Sync {
    /// The current time.
    fn now(&self) -> Timestamp;
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn checked_add_detects_overflow() {
        let late = Timestamp::from_millis(u64::MAX - 1);
        assert_eq!(
            late.checked_add(Duration::from_millis(1)),
            Some(Timestamp::from_millis(u64::MAX))
        );
        assert_eq!(late.checked_add(Duration::from_millis(2)), None);
        assert_eq!(Timestamp::EPOCH.checked_add(Duration::MAX), None);
    }

    #[test]
    fn saturating_since_never_goes_negative() {
        let early = Timestamp::from_millis(10);
        let late = Timestamp::from_millis(25);
        assert_eq!(late.saturating_since(early), Duration::from_millis(15));
        assert_eq!(early.saturating_since(late), Duration::ZERO);
    }

    proptest! {
        #[test]
        fn adding_then_measuring_returns_the_duration(start in 0u64..1 << 62, ms in 0u64..1 << 62) {
            let t = Timestamp::from_millis(start);
            let later = t.checked_add(Duration::from_millis(ms)).unwrap();
            prop_assert!(later >= t);
            prop_assert_eq!(later.saturating_since(t), Duration::from_millis(ms));
            prop_assert_eq!(later.as_millis(), start + ms);
        }
    }
}
