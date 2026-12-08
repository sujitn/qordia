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
use crate::codec;
use crate::connection::{Connection, Listener};
use crate::directory::{self, Directory};
use crate::holding::{Behind, Holding, Ticket};
use crate::outbox::{Close, Outbox};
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
    /// The user put an instance on a user channel, or on none, such as with a channel picker.
    /// The instance hears of it as if it had joined or left itself, or starts there when its
    /// window is still loading.
    SetUserChannel {
        /// The instance.
        instance: &'a InstanceId,
        /// The user channel's id, or `None` for none.
        channel: Option<&'a str>,
    },
    /// What comes of a broadcast the agent held (see [`crate::Held`]).
    Release {
        /// The broadcast.
        ticket: Ticket,
        /// Whether to deliver it. If not, the app that sent it gets `AccessDenied`.
        deliver: bool,
    },
    /// Time passed: what is overdue fails, and each broadcast held too long is delivered. The
    /// runtime sends it regularly.
    Tick,
}

/// Why the agent did not take an input. Nothing is sent back for it: an app that sends a
/// malformed request gets no answer, and its call times out.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rejection {
    /// The instance never connected, or has disconnected.
    #[error("instance {0} is not connected")]
    NotConnected(InstanceId),
    /// An instance of an app or module the desk does not have tried to connect.
    #[error("the desk has no app or module `{0}`")]
    UnknownApp(AppId),
    /// An instance was to be put on a user channel that does not exist.
    #[error("there is no user channel `{0}`")]
    UnknownChannel(String),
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
            Self::NotConnected(_) | Self::UnknownApp(_) | Self::UnknownChannel(_) => {
                ErrorCode::NotFound
            }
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
    /// Whether broadcasts wait for [`Input::Release`].
    pub(crate) hold: bool,
    /// Each instance's broadcast that waits for [`Input::Release`].
    pub(crate) holding: BTreeMap<InstanceId, Holding>,
    /// The last ticket given to a held broadcast.
    pub(crate) tickets: u64,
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
            hold: false,
            holding: BTreeMap::new(),
            tickets: 0,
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
            Input::SetUserChannel { instance, channel } => {
                self.set_user_channel(&mut turn, instance, channel)?;
            }
            Input::Release { ticket, deliver } => self.release(&mut turn, ticket, deliver),
            Input::Tick => self.release_overdue(&mut turn),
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
        let starts_on = self.starts_on.get(&instance).cloned();
        // A page that loads again starts on no channel, as any new page does.
        if let Some(old) = self.connections.get(&instance) {
            if old.user_channel != starts_on {
                turn.channel_changed(&instance);
            }
            self.disconnect(turn, &instance);
        }
        let mut connection = Connection::new(metadata);
        connection.user_channel = starts_on;
        self.connections.insert(instance, connection);
        Ok(())
    }

    fn disconnect(&mut self, turn: &mut Turn<'_>, instance: &InstanceId) {
        for id in self.channels.memberships(instance) {
            self.leave_private(turn, instance, &id);
        }
        self.connections.remove(instance);
        self.holding.remove(instance);
        self.forget_results(turn, instance);
        self.forget_asks(instance);
    }

    /// Takes a message from `from`: answers it now, or once `from`'s held broadcast is
    /// released.
    fn receive(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        json: &str,
    ) -> Result<(), Rejection> {
        if !self.connections.contains_key(from) {
            return Err(Rejection::NotConnected(from.clone()));
        }
        let request = codec::decode(json)?;
        if let Some(holding) = self.holding.get_mut(from) {
            return holding.queue(Behind::Request(turn.now(), Box::new(request)));
        }
        if self.respond(turn, from, request, turn.now()) {
            Ok(())
        } else {
            Err(codec::malformed(json, "not supported"))
        }
    }

    /// Answers `request`, which `from` sent at `arrived`. False when the agent does not handle
    /// it: FDC3 3.0 has no such request, though later versions of the schemas may.
    pub(crate) fn respond(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
        arrived: Timestamp,
    ) -> bool {
        let response = match request {
            AppRequest::GetInfoRequest { meta, .. } => {
                let caller = self.connections.get(from);
                caller.map(|caller| AgentResponse::GetInfoResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: apps::info(&caller.metadata),
                })
            }
            // The agent sends no heartbeats, so an acknowledgement needs nothing.
            AppRequest::HeartbeatAcknowledgementRequest { .. } => None,
            request => match self.answer(turn, from, request, arrived) {
                ControlFlow::Break(response) => response,
                ControlFlow::Continue(_) => return false,
            },
        };
        // Some answers come later, such as an `open`'s once the app it launched is ready.
        if let Some(response) = response {
            turn.send_response(from, response);
        }
        true
    }

    /// Answers a request from `from`, or gives it back when the agent does not handle it.
    fn answer(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
        arrived: Timestamp,
    ) -> ControlFlow<Option<AgentResponse>, AppRequest> {
        let request = self.apps_request(turn, from, request)?;
        let request = self.raise_request(turn, from, request)?;
        let request = self.context_request(turn, from, request, arrived)?;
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
