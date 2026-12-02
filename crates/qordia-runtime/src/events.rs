//! What the runtime announces when app windows come and go.

use qordia_core::{AppId, InstanceId};

/// A change other parts of the platform may react to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// An app window opened.
    AppLaunched {
        /// The app.
        app: AppId,
        /// Its new instance.
        instance: InstanceId,
    },
    /// An app window closed.
    AppClosed {
        /// The app.
        app: AppId,
        /// The instance that closed.
        instance: InstanceId,
    },
}

impl Event {
    /// The event's public name, such as `app.launched`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::AppLaunched { .. } => "app.launched",
            Self::AppClosed { .. } => "app.closed",
        }
    }
}

/// The `EventSink` port: where the runtime publishes [`Event`]s. In M1 the shell logs them;
/// apps receive them over IPC from M3.
pub trait EventSink: Send + Sync {
    /// Publishes one event. It must not block or call back into the runtime.
    fn publish(&self, event: &Event);
}
