//! What one input makes the agent do, and the port its messages go through.

use qordia_core::{AppId, InstanceId};
use qordia_types::fdc3::{AgentEvent, AppRequestMeta, ContextMetadata};

use crate::codec::AgentMessage;
use crate::delivery::context_type;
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

/// A context the agent sends on to an app instance, as a trace shows it.
#[derive(Clone, Copy, Debug)]
pub struct Delivered<'a> {
    /// The instance it goes to.
    pub to: &'a InstanceId,
    /// The event that carries it: `broadcastEvent` or `intentEvent`.
    pub event: &'static str,
    /// The type of the context.
    pub context_type: &'a str,
    /// The channel it went on, for a broadcast.
    pub channel: Option<&'a str>,
    /// The intent raised, for an intent.
    pub intent: Option<&'a str>,
    /// Its metadata: the app that sent it, and its FDC3 `traceId`.
    pub metadata: &'a ContextMetadata,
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
    /// The FDC3 `traceId` of the context the input sent.
    pub(crate) trace: Option<String>,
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

    /// The FDC3 `traceId` of the context the input sent, as the agent stamped it: the app's own,
    /// or one the agent made. `None` when it sent none.
    #[must_use]
    pub fn trace(&self) -> Option<&str> {
        self.trace.as_deref()
    }

    /// The contexts it sends on to app instances, in order.
    pub fn delivered(&self) -> impl Iterator<Item = Delivered<'_>> {
        self.messages.iter().filter_map(|(to, message)| {
            let AgentMessage::Event(event) = message else {
                return None;
            };
            match &**event {
                AgentEvent::BroadcastEvent { payload, .. } => Some(Delivered {
                    to,
                    event: "broadcastEvent",
                    context_type: context_type(&payload.context).ok()?,
                    channel: payload.channel_id.as_deref(),
                    intent: None,
                    metadata: &payload.metadata,
                }),
                AgentEvent::IntentEvent { payload, .. } => Some(Delivered {
                    to,
                    event: "intentEvent",
                    context_type: context_type(&payload.context).ok()?,
                    channel: None,
                    intent: Some(&payload.intent),
                    metadata: &payload.metadata,
                }),
                _ => None,
            }
        })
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
