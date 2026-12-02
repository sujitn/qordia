//! Hard caps on sizes and counts (Power of 10, rule 3). Every limit lives here, once.

use core::fmt;

use crate::error::CoreError;

/// A hard cap. Code that accepts external input checks the matching limit and returns
/// [`CoreError::LimitExceeded`] instead of growing without bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    /// Largest serialized FDC3 context payload, in bytes (1 MiB).
    ContextPayloadBytes,
    /// Most context listeners registered on one channel.
    ListenersPerChannel,
    /// Most windows open at once for one app.
    WindowsPerApp,
    /// Most modules loaded at once.
    Modules,
    /// Largest capacity of any bounded queue.
    QueueDepth,
    /// Longest typed id, in bytes.
    IdLength,
}

impl Limit {
    /// Every limit, so tests can hit each one.
    pub const ALL: [Self; 6] = [
        Self::ContextPayloadBytes,
        Self::ListenersPerChannel,
        Self::WindowsPerApp,
        Self::Modules,
        Self::QueueDepth,
        Self::IdLength,
    ];

    /// The largest allowed value.
    #[must_use]
    pub const fn max(self) -> usize {
        match self {
            Self::ContextPayloadBytes => 1024 * 1024,
            Self::ListenersPerChannel | Self::IdLength => 256,
            Self::WindowsPerApp => 32,
            Self::Modules => 64,
            Self::QueueDepth => 1024,
        }
    }

    /// A stable snake-case name for messages and logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ContextPayloadBytes => "context_payload_bytes",
            Self::ListenersPerChannel => "listeners_per_channel",
            Self::WindowsPerApp => "windows_per_app",
            Self::Modules => "modules",
            Self::QueueDepth => "queue_depth",
            Self::IdLength => "id_length",
        }
    }

    /// Checks `actual` against the cap. Reaching the cap exactly is allowed.
    ///
    /// # Errors
    ///
    /// [`CoreError::LimitExceeded`] when `actual` is above [`Limit::max`].
    pub const fn check(self, actual: usize) -> Result<(), CoreError> {
        let max = self.max();
        if actual > max {
            return Err(CoreError::LimitExceeded {
                limit: self,
                max,
                actual,
            });
        }
        Ok(())
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_limit_allows_its_max_and_rejects_one_more() {
        for limit in Limit::ALL {
            let max = limit.max();
            assert_eq!(limit.check(max), Ok(()), "{limit} at max");
            assert_eq!(
                limit.check(max + 1),
                Err(CoreError::LimitExceeded {
                    limit,
                    max,
                    actual: max + 1
                }),
                "{limit} above max"
            );
        }
    }

    #[test]
    fn context_payload_is_one_mebibyte() {
        assert_eq!(Limit::ContextPayloadBytes.max(), 1_048_576);
    }

    #[test]
    fn names_are_unique_and_displayed() {
        let mut names: Vec<&str> = Limit::ALL.iter().map(|l| l.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Limit::ALL.len());
        assert_eq!(Limit::QueueDepth.to_string(), "queue_depth");
    }
}
