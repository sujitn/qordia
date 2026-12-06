//! What the runtime announces to apps and modules.

use qordia_core::InstanceId;
use qordia_types::choice_cancelled_v1::ChoiceCancelled;
use qordia_types::choice_requested_v1::ChoiceRequested;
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
    /// The resolver module is asked an intent choice.
    ChoiceRequested(ChoiceRequested),
    /// A choice the resolver module was asked no longer waits.
    ChoiceCancelled(ChoiceCancelled),
}

/// The `EventSink` port: where the runtime publishes events.
pub trait EventSink: Send + Sync {
    /// Publishes one event to the pages of `audience`, the only instances that may hear of it.
    /// It must not block or call back into the runtime.
    fn publish(&self, event: &Event, audience: &[InstanceId]);
}
