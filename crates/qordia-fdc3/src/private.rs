//! Private channels: creating them, listening for the other members' events, and leaving.

use std::ops::ControlFlow::{self, Break, Continue};
use std::sync::Arc;

use qordia_core::InstanceId;
use qordia_types::fdc3::{
    AgentEvent, AgentEventMeta, AgentResponse, AgentResponsePayload, AppRequest, ChannelError,
    CreatePrivateChannelErrorResponsePayload, CreatePrivateChannelResponsePayload,
    CreatePrivateChannelSuccessResponsePayload, ListenerUuid,
    PrivateChannelAddEventListenerErrorResponsePayload,
    PrivateChannelAddEventListenerRequestPayload, PrivateChannelAddEventListenerResponsePayload,
    PrivateChannelAddEventListenerSuccessResponsePayload,
    PrivateChannelDisconnectSuccessResponsePayload, PrivateChannelEventType,
    PrivateChannelOnAddContextListenerEventPayload, PrivateChannelOnDisconnectEventPayload,
    PrivateChannelOnUnsubscribeEventPayload,
};

use crate::agent::Agent;
use crate::channel::Kind;
use crate::connection::Listener;
use crate::wire::{Turn, empty};

/// Something a member did on a private channel, which the other members may listen for.
#[derive(Debug)]
pub(crate) enum PrivateEvent {
    /// It added a context listener, for this type or for all.
    AddContextListener(Option<String>),
    /// It removed a context listener, for this type or for all.
    Unsubscribe(Option<String>),
    /// It left the channel.
    Disconnect,
}

impl PrivateEvent {
    const fn kind(&self) -> PrivateChannelEventType {
        match self {
            Self::AddContextListener(_) => PrivateChannelEventType::AddContextListener,
            Self::Unsubscribe(_) => PrivateChannelEventType::Unsubscribe,
            Self::Disconnect => PrivateChannelEventType::Disconnect,
        }
    }

    fn message(&self, meta: AgentEventMeta, channel: &str) -> AgentEvent {
        let private_channel_id = channel.to_owned();
        match self {
            Self::AddContextListener(context_type) => {
                let payload = PrivateChannelOnAddContextListenerEventPayload {
                    context_type: context_type.clone(),
                    private_channel_id,
                };
                AgentEvent::PrivateChannelOnAddContextListenerEvent { meta, payload }
            }
            Self::Unsubscribe(context_type) => {
                let payload = PrivateChannelOnUnsubscribeEventPayload {
                    context_type: context_type.clone(),
                    private_channel_id,
                };
                AgentEvent::PrivateChannelOnUnsubscribeEvent { meta, payload }
            }
            Self::Disconnect => {
                let payload = PrivateChannelOnDisconnectEventPayload { private_channel_id };
                AgentEvent::PrivateChannelOnDisconnectEvent { meta, payload }
            }
        }
    }
}

impl Agent {
    /// Answers a private channel request, or gives the request back.
    pub(crate) fn private_request(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<AgentResponse, AppRequest> {
        Break(match request {
            AppRequest::CreatePrivateChannelRequest { meta, .. } => {
                AgentResponse::CreatePrivateChannelResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.create_private(turn, from),
                }
            }
            AppRequest::PrivateChannelAddEventListenerRequest { meta, payload } => {
                AgentResponse::PrivateChannelAddEventListenerResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.add_private_listener(turn, from, &payload),
                }
            }
            AppRequest::PrivateChannelUnsubscribeEventListenerRequest { meta, payload } => {
                AgentResponse::PrivateChannelUnsubscribeEventListenerResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.remove_private_listener(from, &payload.listener_uuid),
                }
            }
            AppRequest::PrivateChannelDisconnectRequest { meta, payload } => {
                let meta = self.reply(turn, from, &meta);
                if self
                    .channels
                    .get(&payload.channel_id)
                    .is_some_and(|c| c.is_member(from))
                {
                    self.leave_private(turn, from, &payload.channel_id);
                }
                let payload = PrivateChannelDisconnectSuccessResponsePayload {}.into();
                AgentResponse::PrivateChannelDisconnectResponse { meta, payload }
            }
            other => return Continue(other),
        })
    }

    fn create_private(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
    ) -> CreatePrivateChannelResponsePayload {
        match self.channels.create_private(turn.uuid(), from.clone()) {
            Ok(private_channel) => {
                CreatePrivateChannelSuccessResponsePayload { private_channel }.into()
            }
            Err(error) => CreatePrivateChannelErrorResponsePayload { error }.into(),
        }
    }

    fn add_private_listener(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        payload: &PrivateChannelAddEventListenerRequestPayload,
    ) -> PrivateChannelAddEventListenerResponsePayload {
        match self.watch(turn, from, payload) {
            Ok(uuid) => {
                let listener_uuid = ListenerUuid(uuid);
                PrivateChannelAddEventListenerSuccessResponsePayload { listener_uuid }.into()
            }
            Err(error) => PrivateChannelAddEventListenerErrorResponsePayload { error }.into(),
        }
    }

    fn watch(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        payload: &PrivateChannelAddEventListenerRequestPayload,
    ) -> Result<String, ChannelError> {
        let channel = self.channels.usable(&payload.private_channel_id, from)?;
        if !matches!(channel.kind, Kind::Private(_)) {
            return Err(ChannelError::NoChannelFound);
        }
        let connection = self.connections.get_mut(from);
        let connection = connection.ok_or(ChannelError::CreationFailed)?;
        let uuid = turn.uuid();
        let wants = payload.listener_type;
        let listener = Listener::Private {
            channel: payload.private_channel_id.clone(),
            event: wants,
        };
        connection.add(uuid.clone(), listener)?;
        if wants.is_none_or(|event| event == PrivateChannelEventType::AddContextListener) {
            self.replay_context_listeners(turn, from, &payload.private_channel_id);
        }
        Ok(uuid)
    }

    /// Tells `to`, which just started listening on the private channel `id`, of the context
    /// listeners the other members already have there, so it does not miss those added first.
    fn replay_context_listeners(&self, turn: &mut Turn<'_>, to: &InstanceId, id: &str) {
        let Some(Kind::Private(members)) = self.channels.get(id).map(|c| &c.kind) else {
            return;
        };
        let others = members.iter().filter(|member| *member != to);
        let connections = others.filter_map(|member| self.connections.get(member));
        for context_type in connections.flat_map(|c| c.context_types_on(id)) {
            let event = PrivateEvent::AddContextListener(context_type.map(str::to_owned));
            turn.send_after_response(to, event.message(turn.event_meta(), id));
        }
    }

    fn remove_private_listener(
        &mut self,
        from: &InstanceId,
        uuid: &ListenerUuid,
    ) -> AgentResponsePayload {
        if let Some(connection) = self.connections.get_mut(from) {
            connection.remove(&uuid.0, |l| matches!(l, Listener::Private { .. }));
        }
        empty()
    }

    /// `instance` leaves the private channel `id`. Its listeners there go, and the other
    /// members hear of each context listener going, then of the disconnect.
    pub(crate) fn leave_private(&mut self, turn: &mut Turn<'_>, instance: &InstanceId, id: &str) {
        let connection = self.connections.get_mut(instance);
        let dropped = connection.map(|c| c.drop_channel(id)).unwrap_or_default();
        for context_type in dropped {
            self.notify_private(turn, instance, id, &PrivateEvent::Unsubscribe(context_type));
        }
        self.notify_private(turn, instance, id, &PrivateEvent::Disconnect);
        self.channels.leave(id, instance);
    }

    /// Sends `event`, done by `from` on channel `id`, once to each other member listening for
    /// it there. Only private channels have such events.
    pub(crate) fn notify_private(
        &self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        id: &str,
        event: &PrivateEvent,
    ) {
        let Some(Kind::Private(members)) = self.channels.get(id).map(|c| &c.kind) else {
            return;
        };
        let kind = event.kind();
        let mut message = None;
        for instance in members.iter().filter(|member| *member != from) {
            let connection = self.connections.get(instance);
            if connection.is_some_and(|c| c.watches(id, kind)) {
                let message =
                    message.get_or_insert_with(|| Arc::new(event.message(turn.event_meta(), id)));
                turn.send_event(instance, message);
            }
        }
    }
}

#[cfg(test)]
mod tests;
