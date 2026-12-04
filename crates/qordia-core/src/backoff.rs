//! How long to wait between tries.

use core::iter;
use core::time::Duration;

/// The waits between tries: `first`, then twice as long each time, `retries` in all.
pub fn backoff(first: Duration, retries: usize) -> impl Iterator<Item = Duration> {
    iter::successors(Some(first), |wait| wait.checked_mul(2)).take(retries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_double_and_end() {
        let waits: Vec<u64> = backoff(Duration::from_secs(1), 3)
            .map(|wait| wait.as_secs())
            .collect();
        assert_eq!(waits, [1, 2, 4]);
        assert_eq!(backoff(Duration::MAX, 3).count(), 1);
    }
}
