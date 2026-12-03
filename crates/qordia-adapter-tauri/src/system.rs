//! OS-backed implementations of small ports: randomness, the clock, and how long the user has been
//! idle.

use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use qordia_auth::{Entropy, NoEntropy, Presence};
use qordia_core::{Clock, IdGen, Timestamp};

/// The operating system's random source.
#[derive(Debug, Default)]
pub struct OsRandom {
    fallback: AtomicU64,
}

/// Ids need only be unique, not secret, so if the source ever fails, a counter in the top half of
/// the id space keeps them unique for this process.
impl IdGen for OsRandom {
    fn next_u128(&self) -> u128 {
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_ok() {
            return u128::from_le_bytes(bytes);
        }
        let count = self.fallback.fetch_add(1, Ordering::Relaxed);
        (1 << 127) | u128::from(count)
    }
}

impl Entropy for OsRandom {
    fn bytes(&self) -> Result<[u8; 32], NoEntropy> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| NoEntropy)?;
        Ok(bytes)
    }
}

/// The user at the keyboard and mouse. On systems other than Windows and macOS they never idle.
#[derive(Debug, Default)]
pub struct OsPresence;

impl Presence for OsPresence {
    #[cfg(windows)]
    fn idle_for(&self) -> Duration {
        let Ok(last) = winsafe::GetLastInputInfo() else {
            return Duration::ZERO;
        };
        // Both count milliseconds since the computer started, but the last input in 32 bits.
        let now = winsafe::GetTickCount64() & u64::from(u32::MAX);
        let now = u32::try_from(now).unwrap_or(last.dwTime);
        Duration::from_millis(now.wrapping_sub(last.dwTime).into())
    }

    #[cfg(target_os = "macos")]
    fn idle_for(&self) -> Duration {
        use objc2_core_graphics::{CGEventSource, CGEventSourceStateID, CGEventType};
        // `kCGAnyInputEventType`, which the bindings leave out.
        let any = CGEventType(u32::MAX);
        let session = CGEventSourceStateID::CombinedSessionState;
        let idle = CGEventSource::seconds_since_last_event_type(session, any);
        Duration::try_from_secs_f64(idle).unwrap_or_default()
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn idle_for(&self) -> Duration {
        Duration::ZERO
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_reads_the_present() {
        // Later than 2024-01-01.
        assert!(SystemClock.now().as_millis() > 1_704_067_200_000);
    }

    #[cfg(windows)]
    #[test]
    fn idle_time_is_less_than_uptime() {
        let uptime = Duration::from_millis(winsafe::GetTickCount64());
        assert!(OsPresence.idle_for() <= uptime);
    }

    #[test]
    fn random_ids_differ() {
        let random = OsRandom::default();
        assert_ne!(random.next_u128(), random.next_u128());
        assert_ne!(random.bytes(), random.bytes());
    }
}
