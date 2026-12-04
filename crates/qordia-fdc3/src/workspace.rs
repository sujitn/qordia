//! What a workspace keeps of the agent: the contexts on its channels, and who is on which.

use std::collections::BTreeMap;

use qordia_core::{InstanceId, json_length};
use qordia_types::fdc3::{Context, ContextMetadata};
use qordia_types::workspace_v1::{SavedChannel, SavedContext, SavedWindow};
use serde_json::Value;

use crate::agent::Agent;
use crate::delivery::Delivery;

impl Agent {
    /// The user and app channels that hold a context, with their contexts.
    #[must_use]
    pub fn saved_channels(&self) -> Vec<SavedChannel> {
        let channels = self.channels.shared().map(|(id, channel)| SavedChannel {
            id: id.to_owned(),
            contexts: channel.kept().iter().filter_map(save).collect(),
        });
        channels
            .filter(|saved| !saved.contexts.is_empty())
            .collect()
    }

    /// The user channel that `instance` is on, or starts on once it has connected.
    #[must_use]
    pub fn user_channel(&self, instance: &InstanceId) -> Option<&str> {
        match self.connections.get(instance) {
            Some(connection) => connection.user_channel.as_deref(),
            None => self.starts_on.get(instance).map(String::as_str),
        }
    }

    /// Makes the user and app channels hold `channels` and nothing else. Each of `windows` was saved
    /// with them and now is the instance beside it. It starts on the user channel it was on.
    pub fn restore(&mut self, channels: Vec<SavedChannel>, windows: &[(SavedWindow, InstanceId)]) {
        for (window, instance) in windows {
            let channel = window.channel.as_deref();
            if let Some(id) = channel.filter(|id| self.channels.is_user(id)) {
                self.starts_on.insert(instance.clone(), id.to_owned());
            }
        }
        self.channels.clear();
        let now = windows.iter();
        let now = now.map(|(window, instance)| (window.instance_id.as_str(), instance));
        let now: BTreeMap<&str, &InstanceId> = now.collect();
        for SavedChannel { id, contexts } in channels {
            let shared = self.channels.get_or_create(&id).is_ok();
            let Some(channel) = self.channels.get_mut(&id).filter(|_| shared) else {
                continue;
            };
            // The last one kept is the latest.
            let contexts = contexts.into_iter().rev();
            for context in contexts.filter_map(|saved| open(saved, &now)) {
                channel.keep(context);
            }
        }
    }
}

fn save(kept: &Delivery) -> Option<SavedContext> {
    let object = |value| match value {
        Value::Object(fields) => Some(fields),
        _ => None,
    };
    Some(SavedContext {
        context: object(kept.context.0.clone())?,
        metadata: object(serde_json::to_value(&kept.metadata).ok()?)?,
    })
}

/// The context in `saved`, unless no app could have sent it. Its source is the instance that is
/// `now` there for it, or else only the app.
fn open(saved: SavedContext, now: &BTreeMap<&str, &InstanceId>) -> Option<Delivery> {
    let context = Context(Value::Object(saved.context));
    let metadata = serde_json::from_value(Value::Object(saved.metadata.clone()));
    let mut metadata: ContextMetadata = metadata.ok()?;
    let source = &mut metadata.source.instance_id;
    *source = source
        .take()
        .and_then(|was| now.get(was.as_str()))
        .map(ToString::to_string);
    let about = json_length(&saved.metadata);
    Delivery::new(context, metadata, about).ok()
}
