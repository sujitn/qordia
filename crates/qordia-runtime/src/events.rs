//! What the runtime announces to apps and modules.

use qordia_core::InstanceId;
use qordia_manifest::Hotkey;
use qordia_types::choice_cancelled_v1::ChoiceCancelled;
use qordia_types::choice_requested_v1::ChoiceRequested;
use qordia_types::command_run_v1::CommandRun;
use qordia_types::interception_requested_v1::InterceptionRequested;
use qordia_types::monitors_changed_v1::MonitorsChanged;
use qordia_types::notification_created_v1::NotificationCreated;
use qordia_types::session_v1::SessionEvent;
use qordia_types::setting_changed_v1::SettingChanged;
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
    /// The notification center module is given a notification to show.
    NotificationCreated(NotificationCreated),
    /// A module's page is told to run a command it handles.
    CommandRun(CommandRun),
    /// One of a module's settings has a new value for the user.
    SettingChanged(SettingChanged),
    /// A module's interceptor is asked whether to deliver a broadcast.
    InterceptionRequested(InterceptionRequested),
    /// The monitors changed and have settled.
    MonitorsChanged(MonitorsChanged),
}

impl Event {
    /// Its type, such as `notification.created`.
    #[must_use]
    pub(crate) fn kind(&self) -> String {
        match self {
            Self::Window(event) => event.type_.to_string(),
            Self::Session(event) => event.type_.to_string(),
            Self::State(event) => event.type_.to_string(),
            Self::Workspace(event) => event.type_.to_string(),
            Self::ChoiceRequested(event) => event.type_.to_string(),
            Self::ChoiceCancelled(event) => event.type_.to_string(),
            Self::NotificationCreated(event) => event.type_.to_string(),
            Self::CommandRun(event) => event.type_.to_string(),
            Self::SettingChanged(event) => event.type_.to_string(),
            Self::InterceptionRequested(event) => event.type_.to_string(),
            Self::MonitorsChanged(event) => event.type_.to_string(),
        }
    }
}

/// The `EventSink` port: where the runtime publishes events.
pub trait EventSink: Send + Sync {
    /// Publishes one event to the pages of `audience`, the only instances that may hear of it.
    /// It must not block or call back into the runtime.
    fn publish(&self, event: &Event, audience: &[InstanceId]);
}

/// The `SystemNotifier` port: the operating system's notifications, for a desk without a
/// notification center module, or with one that is not listening yet.
pub trait SystemNotifier: Send + Sync {
    /// Shows the user a notification. It must not block or call back into the runtime.
    fn notify(&self, title: &str, body: &str);
}

/// The `Hotkeys` port: keys the operating system gives the desk, whichever window has the
/// keyboard. The runtime asks for them only while one of the desk's windows has it.
pub trait Hotkeys: Send + Sync {
    /// Makes `keys` the desk's hotkeys, in place of those before: none for an empty list. It
    /// returns at once and must not call back into the runtime. A press comes back through
    /// [`Runtime::press`](crate::Runtime::press).
    fn set(&self, keys: &[Hotkey]);
}
