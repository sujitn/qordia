//! A recording fake of the `Transport` port, for tests in any crate.
//!
//! Enable with `qordia-fdc3 = { workspace = true, features = ["fakes"] }` under
//! `[dev-dependencies]`.

use std::sync::{Mutex, MutexGuard, PoisonError};

use qordia_core::InstanceId;
use serde_json::Value;

use crate::agent::{AgentMessage, Transport};

/// Records every message sent: the instance it went to, and the message as JSON.
#[derive(Debug, Default)]
pub struct RecordingTransport {
    sent: Mutex<Vec<(String, Value)>>,
}

impl RecordingTransport {
    /// A transport that has sent nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What was sent since the last call, oldest first.
    pub fn take(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *lock(&self.sent))
    }
}

impl Transport for RecordingTransport {
    fn send(&self, instance: &InstanceId, message: &AgentMessage) {
        let json = serde_json::to_value(message);
        let json = json.unwrap_or_else(|error| Value::String(error.to_string()));
        lock(&self.sent).push((instance.to_string(), json));
    }
}

/// A test that panicked while holding the lock leaves the record usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
