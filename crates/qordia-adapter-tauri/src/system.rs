//! OS-backed implementations of two ports: random instance ids, and events written to the
//! log.

use core::sync::atomic::{AtomicU64, Ordering};

use qordia_core::IdGen;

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
    fn random_ids_differ() {
        let ids = OsRandomIds::default();
        assert_ne!(ids.next_u128(), ids.next_u128());
    }
}
