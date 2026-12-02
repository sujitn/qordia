//! Contexts on channels: broadcasts, context listeners, the current context, and app
//! channels.

use std::ops::ControlFlow::{self, Break, Continue};
use std::sync::Arc;

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{
    AddContextListenerErrorResponsePayload, AddContextListenerRequestPayload,
    AddContextListenerResponsePayload, AddContextListenerSuccessResponsePayload, AgentEvent,
    AgentResponse, AgentResponsePayload, AppRequest, BroadcastEventPayload,
    BroadcastRequestPayload, ChannelError, GetCurrentContextErrorResponsePayload,
    GetCurrentContextRequestPayload, GetCurrentContextResponsePayload,
    GetCurrentContextSuccessResponsePayload, GetOrCreateChannelErrorResponsePayload,
    GetOrCreateChannelResponsePayload, GetOrCreateChannelSuccessResponsePayload, ListenerUuid,
};

use crate::agent::Agent;
use crate::channel;
use crate::connection::Listener;
use crate::directory;
use crate::private::PrivateEvent;
use crate::wire::{Turn, empty};

impl Agent {
    /// Answers a context request, or gives the request back.
    pub(crate) fn context_request(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<AgentResponse, AppRequest> {
        Break(match request {
            AppRequest::BroadcastRequest { meta, payload } => AgentResponse::BroadcastResponse {
                meta: self.reply(turn, from, &meta),
                payload: self.broadcast(turn, from, payload),
            },
            AppRequest::AddContextListenerRequest { meta, payload } => {
                AgentResponse::AddContextListenerResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.add_context_listener(turn, from, payload),
                }
            }
            AppRequest::ContextListenerUnsubscribeRequest { meta, payload } => {
                AgentResponse::ContextListenerUnsubscribeResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.remove_context_listener(turn, from, &payload.listener_uuid),
                }
            }
            AppRequest::GetCurrentContextRequest { meta, payload } => {
                AgentResponse::GetCurrentContextResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.current_context(from, &payload),
                }
            }
            AppRequest::GetOrCreateChannelRequest { meta, payload } => {
                AgentResponse::GetOrCreateChannelResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.get_or_create_channel(&payload.channel_id),
                }
            }
            other => return Continue(other),
        })
    }

    fn broadcast(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        payload: BroadcastRequestPayload,
    ) -> AgentResponsePayload {
        match self.publish(turn, from, payload) {
            Ok(()) => empty(),
            Err(error) => AgentResponsePayload::Variant1 {
                error: error.into(),
            },
        }
    }

    /// Sends a context to every other instance listening on its channel for its type, once
    /// each, then keeps it as the channel's latest of that type.
    fn publish(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        payload: BroadcastRequestPayload,
    ) -> Result<(), ChannelError> {
        let id = payload.channel_id;
        self.channels.usable(&id, from)?;
        let context = channel::check(payload.context)?;
        let sender = self.connections.get(from);
        let originating_app = sender.map(|c| directory::identifier(&c.metadata));
        let event = |turn: &Turn<'_>| {
            Arc::new(AgentEvent::BroadcastEvent {
                meta: turn.event_meta(),
                payload: BroadcastEventPayload {
                    channel_id: Some(id.clone()),
                    context: context.context.clone(),
                    originating_app: originating_app.clone(),
                },
            })
        };
        let mut sent = None;
        for (instance, connection) in &self.connections {
            if instance != from && connection.listens(&id, &context.context_type) {
                let event = sent.get_or_insert_with(|| event(turn));
                turn.send_event(instance, event);
            }
        }
        if let Some(channel) = self.channels.get_mut(&id) {
            channel.keep(context);
        }
        Ok(())
    }

    fn add_context_listener(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        payload: AddContextListenerRequestPayload,
    ) -> AddContextListenerResponsePayload {
        let (channel, context_type) = (payload.channel_id, payload.context_type);
        match self.listen(turn, from, channel, context_type) {
            Ok(uuid) => AddContextListenerSuccessResponsePayload {
                listener_uuid: ListenerUuid(uuid),
            }
            .into(),
            Err(error) => AddContextListenerErrorResponsePayload { error }.into(),
        }
    }

    fn listen(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        channel: Option<String>,
        context_type: Option<String>,
    ) -> Result<String, ChannelError> {
        if let Some(id) = &channel {
            self.channels.usable(id, from)?;
            let on_channel: usize = self.connections.values().map(|c| c.on_channel(id)).sum();
            Limit::ListenersPerChannel
                .check(on_channel + 1)
                .map_err(|_| ChannelError::CreationFailed)?;
        }
        let connection = self.connections.get_mut(from);
        let connection = connection.ok_or(ChannelError::CreationFailed)?;
        let uuid = turn.uuid();
        let listener = Listener::Context {
            channel: channel.clone(),
            context_type: context_type.clone(),
        };
        connection.add(uuid.clone(), listener)?;
        if let Some(id) = channel {
            let event = PrivateEvent::AddContextListener(context_type);
            self.notify_private(turn, from, &id, &event);
        }
        Ok(uuid)
    }

    fn remove_context_listener(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        uuid: &ListenerUuid,
    ) -> AgentResponsePayload {
        let is_context = |l: &Listener| matches!(l, Listener::Context { .. });
        let connection = self.connections.get_mut(from);
        let removed = connection.and_then(|c| c.remove(&uuid.0, is_context));
        if let Some(Listener::Context {
            channel: Some(id),
            context_type,
        }) = removed
        {
            self.notify_private(turn, from, &id, &PrivateEvent::Unsubscribe(context_type));
        }
        empty()
    }

    fn current_context(
        &self,
        from: &InstanceId,
        payload: &GetCurrentContextRequestPayload,
    ) -> GetCurrentContextResponsePayload {
        let wanted = payload.context_type.as_deref();
        match self.channels.usable(&payload.channel_id, from) {
            Ok(channel) => GetCurrentContextSuccessResponsePayload {
                context: channel.current(wanted).cloned(),
            }
            .into(),
            Err(error) => GetCurrentContextErrorResponsePayload { error }.into(),
        }
    }

    fn get_or_create_channel(&mut self, id: &str) -> GetOrCreateChannelResponsePayload {
        match self.channels.get_or_create(id) {
            Ok(channel) => GetOrCreateChannelSuccessResponsePayload { channel }.into(),
            Err(error) => GetOrCreateChannelErrorResponsePayload { error }.into(),
        }
    }
}
