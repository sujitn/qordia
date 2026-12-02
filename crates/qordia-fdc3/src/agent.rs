//! The agent: a state machine fed one input at a time.

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::Arc;

use qordia_core::{AppId, Classify, CoreError, ErrorCode, IdGen, InstanceId, Limit, Timestamp};
use qordia_types::fdc3::{
    AgentEvent, AgentResponse, AgentResponseMeta, AppRequest, AppRequestMeta,
};
use serde::Serialize;

use crate::apps;
use crate::channels::Channels;
use crate::connection::Connection;
use crate::directory::{self, Directory};
use crate::wire::{self, Turn};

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
    /// An instance closed; it no longer sends or receives anything, and leaves its private
    /// channels.
    Disconnected {
        /// The instance.
        instance: &'a InstanceId,
    },
}

/// A message the agent sends: a response to a request, or an event.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum AgentMessage {
    /// The answer to one request.
    Response(Box<AgentResponse>),
    /// Something the instance listens for. One event can go to many instances.
    Event(Arc<AgentEvent>),
}

impl From<AgentResponse> for AgentMessage {
    fn from(response: AgentResponse) -> Self {
        Self::Response(Box::new(response))
    }
}

/// What one input makes the agent send, in the order each instance must receive it.
#[derive(Debug, Default)]
pub struct Outbox {
    messages: Vec<(InstanceId, AgentMessage)>,
}

impl Outbox {
    /// The messages, with the instance each goes to.
    #[must_use]
    pub fn messages(&self) -> &[(InstanceId, AgentMessage)] {
        &self.messages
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
}

/// The port an [`Outbox`] is delivered through: one connection per app instance.
pub trait Transport {
    /// Sends `message` to `instance`. It must not block or call back into the agent, so that
    /// each instance receives messages in the order the agent produced them.
    fn send(&self, instance: &InstanceId, message: &AgentMessage);
}

/// Why the agent did not take an input. Nothing is sent back for it: an app that sends a
/// malformed request gets no answer, and its call times out.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum Rejection {
    /// The instance never connected, or has disconnected.
    #[error("instance {0} is not connected")]
    NotConnected(InstanceId),
    /// An instance of an app the manifest does not list tried to connect.
    #[error("the manifest has no app `{0}`")]
    UnknownApp(AppId),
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
            Self::Limit(error) => error.code(),
            Self::Malformed { .. } => ErrorCode::InvalidInput,
        }
    }
}

/// The FDC3 desktop agent.
#[derive(Debug)]
pub struct Agent {
    directory: Directory,
    pub(crate) connections: BTreeMap<InstanceId, Connection>,
    pub(crate) channels: Channels,
}

impl Agent {
    /// An agent for the apps in `directory`, with nothing connected.
    #[must_use]
    pub fn new(directory: Directory) -> Self {
        Self {
            directory,
            connections: BTreeMap::new(),
            channels: Channels::new(),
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
            Input::Disconnected { instance } => self.disconnect(&mut turn, instance),
        }
        Ok(turn.into_outbox())
    }

    fn connect(
        &mut self,
        turn: &mut Turn<'_>,
        instance: InstanceId,
        app: AppId,
    ) -> Result<(), Rejection> {
        let metadata = self
            .directory
            .instance_metadata(&app, &instance)
            .ok_or(Rejection::UnknownApp(app))?;
        if self.connections.contains_key(&instance) {
            self.disconnect(turn, &instance);
        } else {
            Limit::Windows.check(self.connections.len() + 1)?;
        }
        self.connections.insert(instance, Connection::new(metadata));
        Ok(())
    }

    fn disconnect(&mut self, turn: &mut Turn<'_>, instance: &InstanceId) {
        for id in self.channels.memberships(instance) {
            self.leave_private(turn, instance, &id);
        }
        self.connections.remove(instance);
    }

    fn receive(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        json: &str,
    ) -> Result<(), Rejection> {
        let connection = self.connections.get(from);
        let caller = connection.ok_or_else(|| Rejection::NotConnected(from.clone()))?;
        let request = wire::decode(json)?;
        let response = match request {
            AppRequest::GetInfoRequest { meta, .. } => AgentResponse::GetInfoResponse {
                meta: self.reply(turn, from, &meta),
                payload: apps::info(&caller.metadata),
            },
            request => match self.answer(turn, from, request) {
                ControlFlow::Break(response) => response,
                // Until the agent handles every request.
                ControlFlow::Continue(_) => {
                    return Err(wire::malformed(json, "not supported yet".to_owned()));
                }
            },
        };
        turn.send_response(from, response);
        Ok(())
    }

    /// Answers a request from `from`, or gives it back when the agent does not handle it.
    fn answer(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<AgentResponse, AppRequest> {
        let request = self.context_request(turn, from, request)?;
        let request = self.user_request(turn, from, request)?;
        self.private_request(turn, from, request)
    }

    /// The metadata of the response to `request` from `from`.
    pub(crate) fn reply(
        &self,
        turn: &Turn<'_>,
        from: &InstanceId,
        request: &AppRequestMeta,
    ) -> AgentResponseMeta {
        let source = self
            .connections
            .get(from)
            .map(|c| directory::identifier(&c.metadata));
        turn.reply_meta(request, source)
    }
}
