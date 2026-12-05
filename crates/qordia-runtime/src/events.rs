//! What the runtime announces to apps.

use qordia_core::InstanceId;
use qordia_types::session_v1::SessionEvent;
use qordia_types::state_event_v1::StateEvent;
use qordia_types::windows_v1::WindowEvent;
use qordia_types::workspace_event_v1::WorkspaceEvent;
use serde::Serialize;

/// Something apps may hear of.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum Event {
    /// Something happened to an app window.
    Window(WindowEvent),
    /// The user's session changed.
    Session(SessionEvent),
    /// The value of a state key changed.
    State(StateEvent),
    /// The desk is being saved.
    Workspace(WorkspaceEvent),
}

/// The `EventSink` port: where the runtime publishes events.
pub trait EventSink: Send + Sync {
    /// Publishes one event to the pages of `audience`, the only instances that may hear of it.
    /// It must not block or call back into the runtime.
    fn publish(&self, event: &Event, audience: &[InstanceId]);
}
