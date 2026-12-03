//! What the runtime announces when something happens to an app window.

use qordia_core::InstanceId;
use qordia_types::windows_v1::WindowEvent;

/// The `EventSink` port: where the runtime publishes what happens to app windows.
pub trait EventSink: Send + Sync {
    /// Publishes one event to the pages of `audience`, the only instances that may hear of it.
    /// It must not block or call back into the runtime.
    fn publish(&self, event: &WindowEvent, audience: &[InstanceId]);
}
