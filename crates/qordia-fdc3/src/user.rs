//! User channels and agent events: joining and leaving, the current channel, and listeners for
//! the agent's events.

use std::ops::ControlFlow::{self, Break, Continue};

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{
    AddEventListenerErrorResponsePayload, AddEventListenerRequestPayload,
    AddEventListenerResponsePayload, AddEventListenerSuccessResponsePayload, AgentEvent,
    AgentResponse, AgentResponsePayload, AppRequest, ChannelChangedEventPayload, ChannelError,
    GetCurrentChannelResponsePayload, GetCurrentChannelSuccessResponsePayload,
    GetUserChannelsSuccessResponsePayload, JoinUserChannelErrorResponsePayload,
    JoinUserChannelResponsePayload, JoinUserChannelSuccessResponsePayload,
    LeaveCurrentChannelSuccessResponsePayload, ListenerUuid,
};

use crate::agent::{Agent, Rejection};
use crate::channel::Kind;
use crate::channels::{self, Channels};
use crate::codec::empty;
use crate::connection::Listener;
use crate::holding::Behind;
use crate::turn::Turn;

impl Agent {
    /// Answers a user channel or agent event request, or gives the request back.
    pub(crate) fn user_request(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<AgentResponse, AppRequest> {
        Break(match request {
            AppRequest::GetUserChannelsRequest { meta, .. } => {
                AgentResponse::GetUserChannelsResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: GetUserChannelsSuccessResponsePayload {
                        user_channels: Channels::user_channels(),
                    }
                    .into(),
                }
            }
            AppRequest::JoinUserChannelRequest { meta, payload } => {
                AgentResponse::JoinUserChannelResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.join(turn, from, payload.channel_id),
                }
            }
            AppRequest::LeaveCurrentChannelRequest { meta, .. } => {
                let meta = self.reply(turn, from, &meta);
                self.switch(turn, from, None);
                let payload = LeaveCurrentChannelSuccessResponsePayload {}.into();
                AgentResponse::LeaveCurrentChannelResponse { meta, payload }
            }
            AppRequest::GetCurrentChannelRequest { meta, .. } => {
                AgentResponse::GetCurrentChannelResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.current_channel(from),
                }
            }
            AppRequest::AddEventListenerRequest { meta, payload } => {
                AgentResponse::AddEventListenerResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.add_event_listener(turn, from, payload),
                }
            }
            AppRequest::EventListenerUnsubscribeRequest { meta, payload } => {
                AgentResponse::EventListenerUnsubscribeResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.remove_event_listener(from, &payload.listener_uuid),
                }
            }
            other => return Continue(other),
        })
    }

    /// Puts `instance` on the user channel `id`, or on none, for the user: after what it asked
    /// for while its broadcast is held, and once it connects when its window is still loading.
    ///
    /// # Errors
    ///
    /// [`Rejection::UnknownChannel`] for a user channel that does not exist, and
    /// [`Rejection::Limit`] when too much waits behind its held broadcast, or too many windows
    /// still loading have a channel picked.
    pub(crate) fn set_user_channel(
        &mut self,
        turn: &mut Turn<'_>,
        instance: &InstanceId,
        id: Option<&str>,
    ) -> Result<(), Rejection> {
        if let Some(id) = id.filter(|id| !self.channels.is_user(id)) {
            return Err(Rejection::UnknownChannel(id.to_owned()));
        }
        let id = id.map(str::to_owned);
        if let Some(holding) = self.holding.get_mut(instance) {
            return holding.queue(Behind::UserChannel(id));
        }
        if self.connections.contains_key(instance) {
            self.switch(turn, instance, id);
            return Ok(());
        }
        let changed = self.starts_on.get(instance) != id.as_ref();
        if let Some(id) = id {
            if !self.starts_on.contains_key(instance) {
                Limit::Windows.check(self.starts_on.len() + 1)?;
            }
            self.starts_on.insert(instance.clone(), id);
        } else {
            self.starts_on.remove(instance);
        }
        if changed {
            turn.channel_changed(instance);
        }
        Ok(())
    }

    fn join(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        id: String,
    ) -> JoinUserChannelResponsePayload {
        if self.channels.is_user(&id) {
            self.switch(turn, from, Some(id));
            JoinUserChannelSuccessResponsePayload {}.into()
        } else {
            let error = ChannelError::NoChannelFound;
            JoinUserChannelErrorResponsePayload { error }.into()
        }
    }

    /// Puts `from` on the user channel `id`, or on none, and tells it, as the proxy expects
    /// even when nothing changed.
    pub(crate) fn switch(&mut self, turn: &mut Turn<'_>, from: &InstanceId, id: Option<String>) {
        if self.user_channel(from) != id.as_deref() {
            turn.channel_changed(from);
        }
        self.starts_on.remove(from);
        if let Some(connection) = self.connections.get_mut(from) {
            connection.user_channel.clone_from(&id);
        }
        let event = AgentEvent::ChannelChangedEvent {
            meta: turn.event_meta(),
            payload: ChannelChangedEventPayload::CurrentChannelId(id),
        };
        turn.send_event(from, &event.into());
    }

    fn current_channel(&self, from: &InstanceId) -> GetCurrentChannelResponsePayload {
        let id = self.user_channel(from);
        let channel = id.map(|id| channels::describe(id, &Kind::User));
        GetCurrentChannelSuccessResponsePayload { channel }.into()
    }

    fn add_event_listener(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
        payload: AddEventListenerRequestPayload,
    ) -> AddEventListenerResponsePayload {
        let channel = payload.channel_id.as_deref();
        let usable = channel.map_or(Ok(()), |id| self.channels.usable(id, from).map(drop));
        let listener = Listener::Event {
            channel: payload.channel_id,
            event: payload.type_,
        };
        match usable.and_then(|()| self.add_listener(turn, from, listener)) {
            Ok(listener_uuid) => AddEventListenerSuccessResponsePayload { listener_uuid }.into(),
            Err(error) => AddEventListenerErrorResponsePayload {
                error: error.into(),
            }
            .into(),
        }
    }

    fn remove_event_listener(
        &mut self,
        from: &InstanceId,
        uuid: &ListenerUuid,
    ) -> AgentResponsePayload {
        self.unsubscribe(from, uuid, |l| matches!(l, Listener::Event { .. }));
        empty()
    }
}
