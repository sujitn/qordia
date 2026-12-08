//! One connected app instance: who it is, the user channel it joined, and its listeners.

use std::collections::BTreeMap;

use qordia_core::Limit;
use qordia_types::fdc3::{AppMetadata, ChannelError, Fdc3EventType, PrivateChannelEventType};

use crate::context_types::ContextTypes;

/// What a listener listens for.
#[derive(Debug)]
pub(crate) enum Listener {
    /// Contexts of some types broadcast on a channel, or on the instance's user channel when
    /// `channel` is `None`.
    Context {
        channel: Option<String>,
        types: ContextTypes,
    },
    /// Another member's events of one kind, or of all when `None`, on a private channel.
    Private {
        channel: String,
        event: Option<PrivateChannelEventType>,
    },
    /// The agent's events of one kind, or of all when `None`, about a channel, or about the
    /// instance's user channel when `channel` is `None`.
    Event {
        channel: Option<String>,
        event: Option<Fdc3EventType>,
    },
    /// An intent raised at the instance with a context of some types.
    Intent { intent: String, types: ContextTypes },
}

#[derive(Debug)]
pub(crate) struct Connection {
    /// The instance's app metadata, with its `instanceId`.
    pub(crate) metadata: AppMetadata,
    pub(crate) user_channel: Option<String>,
    /// Every listener, by listener UUID.
    listeners: BTreeMap<String, Listener>,
}

impl Connection {
    pub(crate) const fn new(metadata: AppMetadata) -> Self {
        Self {
            metadata,
            user_channel: None,
            listeners: BTreeMap::new(),
        }
    }

    /// Every listener.
    pub(crate) fn listeners(&self) -> impl Iterator<Item = &Listener> {
        self.listeners.values()
    }

    /// Adds `listener` as `uuid`.
    ///
    /// # Errors
    ///
    /// `CreationFailed` when the instance holds [`Limit::ListenersPerInstance`] listeners.
    pub(crate) fn add(&mut self, uuid: String, listener: Listener) -> Result<(), ChannelError> {
        Limit::ListenersPerInstance
            .check(self.listeners.len() + 1)
            .map_err(|_| ChannelError::CreationFailed)?;
        self.listeners.insert(uuid, listener);
        Ok(())
    }

    /// Removes the listener `uuid` when `kind` accepts it, so one kind of unsubscribe cannot
    /// remove another kind of listener.
    pub(crate) fn remove(&mut self, uuid: &str, kind: fn(&Listener) -> bool) -> Option<Listener> {
        if self.listeners.get(uuid).is_some_and(kind) {
            self.listeners.remove(uuid)
        } else {
            None
        }
    }

    /// Removes every listener on the private channel `id`, and gives the context types of each
    /// context listener among them.
    pub(crate) fn drop_channel(&mut self, id: &str) -> Vec<ContextTypes> {
        let on = |_: &String, listener: &mut Listener| match listener {
            Listener::Context { channel, .. } | Listener::Event { channel, .. } => {
                channel.as_deref() == Some(id)
            }
            Listener::Private { channel, .. } => channel == id,
            Listener::Intent { .. } => false,
        };
        let dropped = self
            .listeners
            .extract_if(.., on)
            .map(|(_, listener)| listener);
        let types = |listener| match listener {
            Listener::Context { types, .. } => Some(types),
            Listener::Private { .. } | Listener::Event { .. } | Listener::Intent { .. } => None,
        };
        dropped.filter_map(types).collect()
    }

    /// The context types of each of its context listeners that names the channel `id`.
    pub(crate) fn context_types_on<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Iterator<Item = &'a ContextTypes> + 'a {
        self.listeners
            .values()
            .filter_map(move |listener| match listener {
                Listener::Context {
                    channel: Some(channel),
                    types,
                } if channel == id => Some(types),
                Listener::Context { .. }
                | Listener::Private { .. }
                | Listener::Event { .. }
                | Listener::Intent { .. } => None,
            })
    }

    /// How many of its context listeners name the channel `id`.
    pub(crate) fn on_channel(&self, id: &str) -> usize {
        self.context_types_on(id).count()
    }

    /// Whether a context of `context_type` broadcast on `channel` reaches it.
    pub(crate) fn listens(&self, channel: &str, context_type: &str) -> bool {
        let user_channel = self.user_channel.as_deref();
        self.listeners.values().any(|listener| match listener {
            Listener::Context { channel: on, types } => {
                on.as_deref().or(user_channel) == Some(channel) && types.take(context_type)
            }
            Listener::Private { .. } | Listener::Event { .. } | Listener::Intent { .. } => false,
        })
    }

    /// Whether it listens for contexts of `context_type` on whatever user channel it joins, as
    /// `fdc3.addContextListener` does. Such a listener also takes the context the instance was
    /// opened with.
    pub(crate) fn listens_anywhere(&self, context_type: &str) -> bool {
        self.listeners.values().any(|listener| match listener {
            Listener::Context {
                channel: None,
                types,
            } => types.take(context_type),
            Listener::Context { .. }
            | Listener::Private { .. }
            | Listener::Event { .. }
            | Listener::Intent { .. } => false,
        })
    }

    /// The context types of each of its listeners for `intent`.
    pub(crate) fn context_types_for<'a>(
        &'a self,
        intent: &'a str,
    ) -> impl Iterator<Item = &'a ContextTypes> + 'a {
        self.listeners
            .values()
            .filter_map(move |listener| match listener {
                Listener::Intent { intent: on, types } if on == intent => Some(types),
                Listener::Context { .. }
                | Listener::Private { .. }
                | Listener::Event { .. }
                | Listener::Intent { .. } => None,
            })
    }

    /// Whether it listens for `intent` with a context of `context_type`, or of any type when
    /// `None`.
    pub(crate) fn listens_for_intent(&self, intent: &str, context_type: Option<&str>) -> bool {
        let takes = |types: &ContextTypes| context_type.is_none_or(|t| types.take(t));
        self.context_types_for(intent).any(takes)
    }

    /// Whether it listens for `event` about the channel `channel`.
    pub(crate) fn hears(&self, event: Fdc3EventType, channel: &str) -> bool {
        let user_channel = self.user_channel.as_deref();
        self.listeners.values().any(|listener| match listener {
            Listener::Event {
                channel: on,
                event: wants,
            } => {
                on.as_deref().or(user_channel) == Some(channel)
                    && wants.is_none_or(|wanted| wanted == event)
            }
            Listener::Context { .. } | Listener::Private { .. } | Listener::Intent { .. } => false,
        })
    }

    /// Whether it listens for `event` on the private channel `channel`.
    pub(crate) fn watches(&self, channel: &str, event: PrivateChannelEventType) -> bool {
        self.listeners.values().any(|listener| match listener {
            Listener::Private {
                channel: on,
                event: wants,
            } => on == channel && wants.is_none_or(|wanted| wanted == event),
            Listener::Context { .. } | Listener::Event { .. } | Listener::Intent { .. } => false,
        })
    }
}
