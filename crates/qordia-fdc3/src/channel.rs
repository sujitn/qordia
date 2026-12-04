//! One channel: who may use it, and the latest context of each type broadcast on it.

use std::collections::BTreeSet;

use qordia_core::{InstanceId, Limit};

use crate::delivery::Delivery;

/// What kind of channel, and for a private channel who may use it.
#[derive(Debug)]
pub(crate) enum Kind {
    User,
    App,
    /// Usable only by its members: the instance that created it, and those it was given to.
    Private(BTreeSet<InstanceId>),
}

#[derive(Debug)]
pub(crate) struct Channel {
    pub(crate) kind: Kind,
    /// The latest context of each type, most recent first.
    kept: Vec<Delivery>,
    bytes: usize,
}

impl Channel {
    pub(crate) const fn new(kind: Kind) -> Self {
        Self {
            kind,
            kept: Vec::new(),
            bytes: 0,
        }
    }

    /// Whether `instance` may use the channel: any instance for user and app channels,
    /// members only for a private one.
    pub(crate) fn admits(&self, instance: &InstanceId) -> bool {
        match &self.kind {
            Kind::User | Kind::App => true,
            Kind::Private(members) => members.contains(instance),
        }
    }

    /// Whether every instance may use it.
    pub(crate) const fn is_shared(&self) -> bool {
        matches!(self.kind, Kind::User | Kind::App)
    }

    /// Whether it is a private channel with `instance` among its members.
    pub(crate) fn is_member(&self, instance: &InstanceId) -> bool {
        matches!(&self.kind, Kind::Private(members) if members.contains(instance))
    }

    /// Keeps `context` as the latest of its type. The oldest types go first while the channel
    /// holds more than [`Limit::ContextTypesPerChannel`] types or
    /// [`Limit::ChannelContextBytes`] bytes.
    pub(crate) fn keep(&mut self, context: Delivery) {
        let same_type = |k: &Delivery| k.context_type == context.context_type;
        if let Some(at) = self.kept.iter().position(same_type) {
            let old = self.kept.remove(at);
            self.bytes -= old.bytes;
        }
        self.bytes += context.bytes;
        self.kept.insert(0, context);
        while self.bytes > Limit::ChannelContextBytes.max()
            || Limit::ContextTypesPerChannel
                .check(self.kept.len())
                .is_err()
        {
            let Some(oldest) = self.kept.pop() else { break };
            self.bytes -= oldest.bytes;
        }
        debug_assert!(self.bytes <= Limit::ChannelContextBytes.max());
    }

    /// Forgets the context of `context_type`, or every context when it is `None`.
    pub(crate) fn clear(&mut self, context_type: Option<&str>) {
        let cleared = |k: &Delivery| context_type.is_none_or(|cleared| k.context_type == cleared);
        self.kept.retain(|k| !cleared(k));
        self.bytes = self.kept.iter().map(|k| k.bytes).sum();
    }

    /// The latest context of each type, most recent first.
    pub(crate) fn kept(&self) -> &[Delivery] {
        &self.kept
    }

    /// The latest context of `context_type`, or the latest of any type when it is `None`.
    pub(crate) fn current(&self, context_type: Option<&str>) -> Option<&Delivery> {
        match context_type {
            None => self.kept.first(),
            Some(wanted) => self.kept.iter().find(|k| k.context_type == wanted),
        }
    }
}

#[cfg(test)]
mod tests {
    use qordia_types::fdc3::Context;
    use serde_json::json;

    use super::*;

    /// A context of `context_type` that counts as `bytes` bytes.
    fn context(context_type: &str, bytes: usize) -> Delivery {
        let metadata = json!({ "source": { "appId": "blotter" }, "timestamp": "", "traceId": "" });
        Delivery {
            context_type: context_type.to_owned(),
            context: Context(json!({ "type": context_type })),
            metadata: serde_json::from_value(metadata).unwrap(),
            bytes,
        }
    }

    #[test]
    fn a_channel_keeps_the_latest_of_each_type() {
        let mut channel = Channel::new(Kind::App);
        channel.keep(context("a", 1));
        channel.keep(context("b", 2));
        channel.keep(context("a", 3));
        let bytes = |wanted| channel.current(wanted).map(|kept| kept.bytes);
        assert_eq!(bytes(None), Some(3));
        assert_eq!(bytes(Some("b")), Some(2));
        assert_eq!(bytes(Some("c")), None);
        assert_eq!(channel.kept.len(), 2);
    }

    #[test]
    fn clearing_makes_room_again() {
        let mut channel = Channel::new(Kind::App);
        for context_type in ["a", "b", "c"] {
            channel.keep(context(context_type, 10));
        }
        channel.clear(Some("b"));
        assert_eq!((channel.kept.len(), channel.bytes), (2, 20));
        channel.clear(None);
        assert_eq!((channel.kept.len(), channel.bytes), (0, 0));
    }

    #[test]
    fn the_oldest_types_go_when_a_channel_holds_too_much() {
        let max = Limit::ChannelContextBytes.max();
        let mut channel = Channel::new(Kind::App);
        channel.keep(context("old", 100));
        channel.keep(context("new", max - 100));
        assert!(channel.current(Some("old")).is_some(), "at the cap");
        channel.keep(context("newer", 1));
        assert!(channel.current(Some("old")).is_none());
        assert!(channel.current(Some("new")).is_some());
        channel.keep(context("full", max));
        assert_eq!(channel.kept.len(), 1);
    }

    #[test]
    fn the_oldest_types_go_when_a_channel_holds_too_many() {
        let max = Limit::ContextTypesPerChannel.max();
        let mut channel = Channel::new(Kind::App);
        for n in 0..max {
            channel.keep(context(&format!("t{n}"), 0));
        }
        assert!(channel.current(Some("t0")).is_some(), "at the cap");
        channel.keep(context("one-more", 0));
        assert_eq!(channel.kept.len(), max);
        assert!(channel.current(Some("t0")).is_none());
        assert!(channel.current(Some("t1")).is_some());
    }
}
