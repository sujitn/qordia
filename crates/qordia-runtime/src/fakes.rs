//! Fakes of the runtime's own ports, for tests.

use std::sync::Mutex;

use qordia_core::{InstanceId, lock};
use qordia_manifest::Hotkey;
use serde_json::Value;

use crate::events::{Event, EventSink, Hotkeys, SystemNotifier};

/// Records every event, as pages get it, with the instances that may hear of it.
#[derive(Debug, Default)]
pub struct RecordingEvents(Mutex<Vec<(Value, Vec<InstanceId>)>>);

impl RecordingEvents {
    /// The events since the last look.
    pub fn take(&self) -> Vec<(Value, Vec<InstanceId>)> {
        core::mem::take(&mut *lock(&self.0))
    }
}

impl EventSink for RecordingEvents {
    fn publish(&self, event: &Event, audience: &[InstanceId]) {
        let event = serde_json::to_value(event).unwrap_or_default();
        lock(&self.0).push((event, audience.to_vec()));
    }
}

/// Records the title and body of every notification the operating system is asked to show.
#[derive(Debug, Default)]
pub struct RecordingNotifier(Mutex<Vec<(String, String)>>);

impl RecordingNotifier {
    /// The notifications since the last look.
    pub fn take(&self) -> Vec<(String, String)> {
        core::mem::take(&mut *lock(&self.0))
    }
}

impl SystemNotifier for RecordingNotifier {
    fn notify(&self, title: &str, body: &str) {
        lock(&self.0).push((title.to_owned(), body.to_owned()));
    }
}

/// Records each set of hotkeys the operating system is asked for, as text.
#[derive(Debug, Default)]
pub struct RecordingHotkeys(Mutex<Vec<Vec<String>>>);

impl RecordingHotkeys {
    /// The sets asked for since the last look.
    pub fn take(&self) -> Vec<Vec<String>> {
        core::mem::take(&mut *lock(&self.0))
    }
}

impl Hotkeys for RecordingHotkeys {
    fn set(&self, keys: &[Hotkey]) {
        lock(&self.0).push(keys.iter().map(ToString::to_string).collect());
    }
}
