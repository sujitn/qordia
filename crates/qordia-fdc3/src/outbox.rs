//! What one input makes the agent do, and the port its messages go through.

use qordia_core::{AppId, InstanceId};
use qordia_types::fdc3::AppRequestMeta;

use crate::codec::AgentMessage;
use crate::holding::Held;

/// An app instance for the runtime to start, such as for `open`. The agent chose its id. The
/// runtime opens the instance's window under that id, and reports an instance it cannot start
/// as [`crate::Input::Disconnected`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The new instance.
    pub instance: InstanceId,
    /// Its app.
    pub app: AppId,
}

/// A window for the runtime to close, since the app in it called `fdc3.close()`. The runtime hands
/// back one it cannot close, as [`crate::Input::CloseFailed`].
#[derive(Clone, Debug)]
pub struct Close {
    /// The instance whose window it is.
    pub instance: InstanceId,
    /// The request to answer when the window stays.
    pub(crate) request: AppRequestMeta,
}

/// What one input makes the agent do: messages to send, in the order each instance must
/// receive them, app instances to start and windows to close once they are sent, broadcasts it
/// holds for the interceptors, and the instances whose user channel changed.
#[derive(Debug, Default)]
pub struct Outbox {
    messages: Vec<(InstanceId, AgentMessage)>,
    launches: Vec<Launch>,
    closes: Vec<Close>,
    holds: Vec<Held>,
    channels_changed: Vec<InstanceId>,
}

impl Outbox {
    /// The app instances to start.
    #[must_use]
    pub fn launches(&self) -> &[Launch] {
        &self.launches
    }

    /// The windows to close.
    #[must_use]
    pub fn closes(&self) -> &[Close] {
        &self.closes
    }

    /// The broadcasts held, each until [`crate::Input::Release`] says what comes of it.
    #[must_use]
    pub fn holds(&self) -> &[Held] {
        &self.holds
    }

    /// The instances now on another user channel, or on none, each once: [`crate::Agent::user_channel`]
    /// tells which. An instance that closes is not among them.
    #[must_use]
    pub fn channels_changed(&self) -> &[InstanceId] {
        &self.channels_changed
    }

    /// Sends every message through `transport`, in order.
    pub fn deliver(&self, transport: &dyn Transport) {
        for (instance, message) in &self.messages {
            transport.send(instance, message);
        }
    }

    pub(crate) fn push(&mut self, instance: InstanceId, message: AgentMessage) {
        self.messages.push((instance, message));
    }

    pub(crate) fn launch(&mut self, launch: Launch) {
        self.launches.push(launch);
    }

    pub(crate) fn close(&mut self, close: Close) {
        self.closes.push(close);
    }

    pub(crate) fn hold(&mut self, held: Held) {
        self.holds.push(held);
    }

    pub(crate) fn channel_changed(&mut self, instance: &InstanceId) {
        if !self.channels_changed.contains(instance) {
            self.channels_changed.push(instance.clone());
        }
    }
}

/// The port an [`Outbox`] is delivered through: one connection per app instance.
pub trait Transport: Send + Sync {
    /// Sends `message` to `instance`. It must not block or call back into the agent, so that
    /// each instance receives messages in the order the agent produced them.
    fn send(&self, instance: &InstanceId, message: &AgentMessage);
}
