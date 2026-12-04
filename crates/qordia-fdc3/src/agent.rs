//! The agent: a state machine fed one input at a time.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use qordia_core::{AppId, Classify, CoreError, ErrorCode, IdGen, InstanceId, Limit, Timestamp};
use qordia_types::fdc3::{
    AgentResponse, AgentResponseMeta, AppIdentifier, AppRequest, AppRequestMeta, ChannelError,
    ListenerUuid,
};

use crate::apps;
use crate::channels::Channels;
use crate::codec::{self, AgentMessage};
use crate::connection::{Connection, Listener};
use crate::directory::{self, Directory};
use crate::results::Owed;
use crate::turn::Turn;
use crate::waiting::Waiting;

/// What happened, fed to [`Agent::handle`] one at a time.
#[derive(Debug)]
pub enum Input<'a> {
    /// An app instance opened its connection. A second connection from the same instance (a
    /// reload) starts it afresh, as if it had disconnected first.
    Connected {
        /// The instance.
        instance: InstanceId,
        /// Its app, from the window registry, never from a message, so an app cannot pass
        /// itself off as another.
        app: AppId,
    },
    /// A message from a connected instance.
    Message {
        /// The instance that sent it.
        from: &'a InstanceId,
        /// The message, as the JSON it sent.
        json: &'a str,
    },
    /// An instance closed, or could not be launched. It no longer sends or receives anything,
    /// leaves its private channels, and what waits on it fails.
    Disconnected {
        /// The instance.
        instance: &'a InstanceId,
    },
    /// The runtime could not close a window the agent asked it to.
    CloseFailed(&'a Close),
    /// Time passed: what is overdue fails. The runtime sends it regularly.
    Tick,
}

/// An app instance for the runtime to start, such as for `open`. The agent chose its id. The
/// runtime opens the instance's window under that id, and reports an instance it cannot start
/// as [`Input::Disconnected`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The new instance.
    pub instance: InstanceId,
    /// Its app.
    pub app: AppId,
}

/// A window for the runtime to close, since the app in it called `fdc3.close()`. The runtime hands
/// back one it cannot close, as [`Input::CloseFailed`].
#[derive(Clone, Debug)]
pub struct Close {
    /// The instance whose window it is.
    pub instance: InstanceId,
    /// The request to answer when the window stays.
    pub(crate) request: AppRequestMeta,
}

/// What one input makes the agent do: messages to send, in the order each instance must
/// receive them, and app instances to start and windows to close once they are sent.
#[derive(Debug, Default)]
pub struct Outbox {
    messages: Vec<(InstanceId, AgentMessage)>,
    launches: Vec<Launch>,
    closes: Vec<Close>,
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
}

/// The port an [`Outbox`] is delivered through: one connection per app instance.
pub trait Transport: Send + Sync {
    /// Sends `message` to `instance`. It must not block or call back into the agent, so that
    /// each instance receives messages in the order the agent produced them.
    fn send(&self, instance: &InstanceId, message: &AgentMessage);
}

/// Why the agent did not take an input. Nothing is sent back for it: an app that sends a
/// malformed request gets no answer, and its call times out.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rejection {
    /// The instance never connected, or has disconnected.
    #[error("instance {0} is not connected")]
    NotConnected(InstanceId),
    /// An instance of an app the manifest does not list tried to connect.
    #[error("the manifest has no app `{0}`")]
    UnknownApp(AppId),
    /// An instance tried to connect under the id of another app's instance, connected or
    /// being launched.
    #[error("instance {0} belongs to an app other than `{1}`")]
    OtherApp(InstanceId, AppId),
    /// A cap was reached, such as [`Limit::MessageBytes`] or [`Limit::Windows`].
    #[error(transparent)]
    Limit(#[from] CoreError),
    /// The message is not an FDC3 request.
    #[error("malformed {} (requestUuid {}): {reason}", kind.as_deref().unwrap_or("message"), request_uuid.as_deref().unwrap_or("unknown"))]
    Malformed {
        /// Its `type`, when that can be read.
        kind: Option<String>,
        /// Its `meta.requestUuid`, when that can be read.
        request_uuid: Option<String>,
        /// What is wrong with it.
        reason: String,
    },
}

impl Classify for Rejection {
    fn code(&self) -> ErrorCode {
        match self {
            Self::NotConnected(_) | Self::UnknownApp(_) => ErrorCode::NotFound,
            Self::OtherApp(..) => ErrorCode::Conflict,
            Self::Limit(error) => error.code(),
            Self::Malformed { .. } => ErrorCode::InvalidInput,
        }
    }
}

/// The FDC3 desktop agent.
#[derive(Debug)]
pub struct Agent {
    pub(crate) directory: Directory,
    pub(crate) connections: BTreeMap<InstanceId, Connection>,
    pub(crate) channels: Channels,
    /// The user channel each restored instance starts on, until it joins or leaves one itself.
    pub(crate) starts_on: BTreeMap<InstanceId, String>,
    /// Answers waiting on instances, in the order they were asked for.
    pub(crate) waiting: Vec<Waiting>,
    /// Intent results owed, by the event UUID of the intent they answer.
    pub(crate) results: BTreeMap<String, Owed>,
}

impl Agent {
    /// An agent for the apps in `directory`, with nothing connected.
    #[must_use]
    pub fn new(directory: Directory) -> Self {
        Self {
            directory,
            connections: BTreeMap::new(),
            channels: Channels::new(),
            starts_on: BTreeMap::new(),
            waiting: Vec::new(),
            results: BTreeMap::new(),
        }
    }

    /// Takes one input at time `now`, with new ids from `ids`.
    ///
    /// # Errors
    ///
    /// A [`Rejection`] when the input cannot be taken. The agent is unchanged.
    pub fn handle(
        &mut self,
        now: Timestamp,
        ids: &dyn IdGen,
        input: Input<'_>,
    ) -> Result<Outbox, Rejection> {
        let mut turn = Turn::new(now, ids);
        match input {
            Input::Connected { instance, app } => self.connect(&mut turn, instance, app)?,
            Input::Message { from, json } => self.receive(&mut turn, from, json)?,
            Input::Disconnected { instance } => {
                self.disconnect(&mut turn, instance);
                self.abandon(&mut turn, instance);
                self.starts_on.remove(instance);
            }
            Input::CloseFailed(close) => self.close_failed(&mut turn, close),
            Input::Tick => {}
        }
        self.settle(&mut turn);
        self.settle_results(&mut turn);
        Ok(turn.into_outbox())
    }

    fn connect(
        &mut self,
        turn: &mut Turn<'_>,
        instance: InstanceId,
        app: AppId,
    ) -> Result<(), Rejection> {
        match self.app_of(&instance) {
            Some(owner) if owner != app.as_str() => return Err(Rejection::OtherApp(instance, app)),
            // A reload, or an instance the agent launched, which holds its place already.
            Some(_) => {}
            None => Limit::Windows.check(self.instances_held() + 1)?,
        }
        let metadata = self
            .directory
            .instance_metadata(&app, &instance)
            .ok_or(Rejection::UnknownApp(app))?;
        if self.connections.contains_key(&instance) {
            self.disconnect(turn, &instance);
        }
        let mut connection = Connection::new(metadata);
        connection.user_channel = self.starts_on.get(&instance).cloned();
        self.connections.insert(instance, connection);
        Ok(())
    }

    fn disconnect(&mut self, turn: &mut Turn<'_>, instance: &InstanceId) {
        for id in self.channels.memberships(instance) {
            self.leave_private(turn, instance, &id);
        }
        self.connections.remove(instance);
        self.forget_results(turn, instance);
        self.forget_asks(instance);
    }

    fn receive(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        json: &str,
    ) -> Result<(), Rejection> {
        let connection = self.connections.get(from);
        let caller = connection.ok_or_else(|| Rejection::NotConnected(from.clone()))?;
        let request = codec::decode(json)?;
        let response = match request {
            AppRequest::GetInfoRequest { meta, .. } => Some(AgentResponse::GetInfoResponse {
                meta: self.reply(turn, from, &meta),
                payload: apps::info(&caller.metadata),
            }),
            // The agent sends no heartbeats, so an acknowledgement needs nothing.
            AppRequest::HeartbeatAcknowledgementRequest { .. } => None,
            request => match self.answer(turn, from, request) {
                ControlFlow::Break(response) => response,
                // FDC3 3.0 has no such request. Later versions of the schemas may.
                ControlFlow::Continue(_) => {
                    return Err(codec::malformed(json, "not supported"));
                }
            },
        };
        // Some answers come later, such as an `open`'s once the app it launched is ready.
        if let Some(response) = response {
            turn.send_response(from, response);
        }
        Ok(())
    }

    /// Answers a request from `from`, or gives it back when the agent does not handle it.
    fn answer(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<Option<AgentResponse>, AppRequest> {
        let request = self.apps_request(turn, from, request)?;
        let request = self.raise_request(turn, from, request)?;
        let request = self.context_request(turn, from, request).map_break(Some)?;
        let request = self.user_request(turn, from, request).map_break(Some)?;
        let request = self.intent_request(turn, from, request).map_break(Some)?;
        self.private_request(turn, from, request).map_break(Some)
    }

    /// The metadata of the response to `request` from `from`.
    pub(crate) fn reply(
        &self,
        turn: &Turn<'_>,
        from: &InstanceId,
        request: &AppRequestMeta,
    ) -> AgentResponseMeta {
        turn.reply_meta(request, self.identify(from))
    }

    /// Sends `to` the response to its `request`, made from the response's metadata, unless `to`
    /// is gone, as it can be by the time a later turn answers.
    pub(crate) fn answer_later(
        &self,
        turn: &mut Turn<'_>,
        to: &InstanceId,
        request: &AppRequestMeta,
        response: impl FnOnce(AgentResponseMeta) -> AgentResponse,
    ) {
        if self.connections.contains_key(to) {
            let meta = self.reply(turn, to, request);
            turn.send_response(to, response(meta));
        }
    }

    /// Adds `listener` to `from`, and gives its new UUID.
    ///
    /// # Errors
    ///
    /// `CreationFailed` when `from` holds [`Limit::ListenersPerInstance`] listeners.
    pub(crate) fn add_listener(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
        listener: Listener,
    ) -> Result<ListenerUuid, ChannelError> {
        let connection = self.connections.get_mut(from);
        let connection = connection.ok_or(ChannelError::CreationFailed)?;
        let uuid = turn.uuid();
        connection.add(uuid.clone(), listener)?;
        Ok(ListenerUuid(uuid))
    }

    /// Removes `from`'s listener `uuid` when `kind` accepts it, and gives it back.
    pub(crate) fn unsubscribe(
        &mut self,
        from: &InstanceId,
        uuid: &ListenerUuid,
        kind: fn(&Listener) -> bool,
    ) -> Option<Listener> {
        self.connections.get_mut(from)?.remove(&uuid.0, kind)
    }

    /// The connected instance `instance` as other apps see it.
    pub(crate) fn identify(&self, instance: &InstanceId) -> Option<AppIdentifier> {
        let connection = self.connections.get(instance);
        connection.map(|c| directory::identifier(&c.metadata))
    }
}
