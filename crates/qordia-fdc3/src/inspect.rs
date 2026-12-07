//! What the agent holds, for a developer: its channels with their contexts, and each connected
//! instance with its listeners.

use qordia_core::{InstanceId, Limit};
use qordia_types::desk_snapshot_v1::{
    InspectedChannel, InspectedChannelType, InspectedContext, InspectedInstance, InspectedListener,
    InspectedListenerKind,
};
use qordia_types::fdc3::ContextMetadata;

use crate::agent::Agent;
use crate::channel::{Channel, Kind};
use crate::connection::Listener;
use crate::delivery::{Delivery, object};

impl Agent {
    /// Its channels, the user channels first, each with its latest contexts. A context that
    /// would take them past [`Limit::InspectedContextBytes`] in all is left out, with what its
    /// app said about it: its type, size and the metadata the agent gave it are kept.
    #[must_use]
    pub fn inspect_channels(&self) -> Vec<InspectedChannel> {
        let mut budget = Limit::InspectedContextBytes.max();
        let (user, others): (Vec<_>, Vec<_>) = self
            .channels
            .all()
            .partition(|(_, channel)| matches!(channel.kind, Kind::User));
        let channels = user.into_iter().chain(others);
        channels
            .map(|(id, channel)| inspect_channel(id, channel, &mut budget))
            .collect()
    }

    /// Each connected instance, with the user channel it is on and its listeners.
    #[must_use]
    pub fn inspect_instances(&self) -> Vec<InspectedInstance> {
        let connections = self.connections.iter();
        connections
            .map(|(instance, connection)| InspectedInstance {
                instance_id: instance.to_string(),
                app_id: connection.metadata.app_id.clone(),
                channel: connection.user_channel.clone(),
                listeners: connection.listeners().map(inspect_listener).collect(),
            })
            .collect()
    }

    /// Whether `instance` is connected.
    #[must_use]
    pub fn is_connected(&self, instance: &InstanceId) -> bool {
        self.connections.contains_key(instance)
    }
}

fn inspect_channel(id: &str, channel: &Channel, budget: &mut usize) -> InspectedChannel {
    let (type_, members) = match &channel.kind {
        Kind::User => (InspectedChannelType::User, Vec::new()),
        Kind::App => (InspectedChannelType::App, Vec::new()),
        Kind::Private(members) => (
            InspectedChannelType::Private,
            members.iter().map(ToString::to_string).collect(),
        ),
    };
    let contexts = channel
        .kept()
        .iter()
        .map(|kept| inspect_context(kept, budget));
    InspectedChannel {
        id: id.to_owned(),
        type_,
        members,
        contexts: contexts.collect(),
    }
}

/// `kept`, whole if it fits in what is left of `budget`.
fn inspect_context(kept: &Delivery, budget: &mut usize) -> InspectedContext {
    let fits = kept.bytes <= *budget;
    let shown = if fits {
        *budget -= kept.bytes;
        object(kept.context.0.clone())
    } else {
        None
    };
    let metadata = &kept.metadata;
    let metadata = if fits {
        serde_json::to_value(metadata)
    } else {
        // What the app said about a context counts towards its size, so it goes with it.
        serde_json::to_value(ContextMetadata {
            source: metadata.source.clone(),
            timestamp: metadata.timestamp.clone(),
            trace_id: metadata.trace_id.clone(),
            anti_replay: None,
            custom: None,
            signature: None,
        })
    };
    InspectedContext {
        type_: kept.context_type.clone(),
        bytes: u64::try_from(kept.bytes).unwrap_or(u64::MAX),
        context: shown,
        metadata: metadata.ok().and_then(object).unwrap_or_default(),
    }
}

fn inspect_listener(listener: &Listener) -> InspectedListener {
    let mut inspected = InspectedListener {
        kind: InspectedListenerKind::Context,
        channel: None,
        intent: None,
        event: None,
        context_types: Vec::new(),
    };
    match listener {
        Listener::Context { channel, types } => {
            inspected.channel.clone_from(channel);
            inspected.context_types = types.as_slice().to_vec();
        }
        Listener::Intent { intent, types } => {
            inspected.kind = InspectedListenerKind::Intent;
            inspected.intent = Some(intent.clone());
            inspected.context_types = types.as_slice().to_vec();
        }
        Listener::Event { channel, event } => {
            inspected.kind = InspectedListenerKind::Event;
            inspected.channel.clone_from(channel);
            inspected.event = event.map(|event| event.to_string());
        }
        Listener::Private { channel, event } => {
            inspected.kind = InspectedListenerKind::PrivateChannel;
            inspected.channel = Some(channel.clone());
            inspected.event = event.map(|event| event.to_string());
        }
    }
    inspected
}
