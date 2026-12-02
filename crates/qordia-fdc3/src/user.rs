//! User channels and agent events: joining and leaving, the current channel, and listeners
//! for the instance's channel changing.

use std::ops::ControlFlow::{self, Break, Continue};

use qordia_core::InstanceId;
use qordia_types::fdc3::{
    AddEventListenerErrorResponsePayload, AddEventListenerResponsePayload,
    AddEventListenerSuccessResponsePayload, AgentEvent, AgentResponse, AgentResponsePayload,
    AppRequest, ChannelChangedEventPayload, ChannelError, GetCurrentChannelResponsePayload,
    GetCurrentChannelSuccessResponsePayload, GetUserChannelsSuccessResponsePayload,
    JoinUserChannelErrorResponsePayload, JoinUserChannelResponsePayload,
    JoinUserChannelSuccessResponsePayload, LeaveCurrentChannelSuccessResponsePayload, ListenerUuid,
};

use crate::agent::Agent;
use crate::channel::Kind;
use crate::channels::{self, Channels};
use crate::connection::Listener;
use crate::wire::{Turn, empty};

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
            AppRequest::AddEventListenerRequest { meta, .. } => {
                AgentResponse::AddEventListenerResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.add_event_listener(turn, from),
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

    fn join(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        id: String,
    ) -> JoinUserChannelResponsePayload {
        if matches!(self.channels.get(&id).map(|c| &c.kind), Some(Kind::User)) {
            self.switch(turn, from, Some(id));
            JoinUserChannelSuccessResponsePayload {}.into()
        } else {
            let error = ChannelError::NoChannelFound;
            JoinUserChannelErrorResponsePayload { error }.into()
        }
    }

    /// Puts `from` on the user channel `id`, or on none, and tells it, as the proxy expects
    /// even when nothing changed.
    fn switch(&mut self, turn: &mut Turn<'_>, from: &InstanceId, id: Option<String>) {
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
        let id = self
            .connections
            .get(from)
            .and_then(|c| c.user_channel.as_deref());
        let channel = id.map(|id| channels::describe(id, &Kind::User));
        GetCurrentChannelSuccessResponsePayload { channel }.into()
    }

    fn add_event_listener(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
    ) -> AddEventListenerResponsePayload {
        let uuid = turn.uuid();
        let added = match self.connections.get_mut(from) {
            Some(connection) => connection.add(uuid.clone(), Listener::ChannelChanged),
            None => Err(ChannelError::CreationFailed),
        };
        match added {
            Ok(()) => AddEventListenerSuccessResponsePayload {
                listener_uuid: ListenerUuid(uuid),
            }
            .into(),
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
        if let Some(connection) = self.connections.get_mut(from) {
            connection.remove(&uuid.0, |l| matches!(l, Listener::ChannelChanged));
        }
        empty()
    }
}
