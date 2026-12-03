//! OS-backed implementations of three ports: random instance ids, the clock, and events
//! written to the log.

use core::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use qordia_core::{Clock, IdGen, Timestamp};

use qordia_runtime::{Event, EventSink};

/// Instance ids from the operating system's random source. Ids need only be unique, not
/// secret, so if the source ever fails, a counter in the top half of the id space keeps
/// them unique for this process.
#[derive(Debug, Default)]
pub struct OsRandomIds {
    fallback: AtomicU64,
}

impl IdGen for OsRandomIds {
    fn next_u128(&self) -> u128 {
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_ok() {
            return u128::from_le_bytes(bytes);
        }
        let count = self.fallback.fetch_add(1, Ordering::Relaxed);
        (1 << 127) | u128::from(count)
    }
}

/// The system's wall clock, which also stamps the desktop agent's messages. A time before 1970
/// reads as 1970.
#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let millis = since.unwrap_or_default().as_millis();
        Timestamp::from_millis(u64::try_from(millis).unwrap_or(u64::MAX))
    }
}

/// Writes every event to the log. Apps receive events over IPC from M3.
#[derive(Debug)]
pub struct LogEvents;

impl EventSink for LogEvents {
    fn publish(&self, event: &Event) {
        tracing::info!(name = event.name(), ?event, "platform event");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_reads_the_present() {
        // Later than 2024-01-01.
        assert!(SystemClock.now().as_millis() > 1_704_067_200_000);
    }

    #[test]
    fn random_ids_differ() {
        let ids = OsRandomIds::default();
        assert_ne!(ids.next_u128(), ids.next_u128());
    }
}
