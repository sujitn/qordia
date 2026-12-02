//! One channel: who may use it, and the latest context of each type broadcast on it.

use std::collections::BTreeSet;
use std::io;

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{ChannelError, Context};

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
    kept: Vec<Checked>,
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

    /// Whether it is a private channel with `instance` among its members.
    pub(crate) fn is_member(&self, instance: &InstanceId) -> bool {
        matches!(&self.kind, Kind::Private(members) if members.contains(instance))
    }

    /// Keeps `context` as the latest of its type. The oldest types go first while the channel
    /// holds more than [`Limit::ContextTypesPerChannel`] types or
    /// [`Limit::ChannelContextBytes`] bytes.
    pub(crate) fn keep(&mut self, context: Checked) {
        let same_type = |k: &Checked| k.context_type == context.context_type;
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

    /// The latest context of `context_type`, or the latest of any type when it is `None`.
    pub(crate) fn current(&self, context_type: Option<&str>) -> Option<&Context> {
        let kept = match context_type {
            None => self.kept.first(),
            Some(wanted) => self.kept.iter().find(|k| k.context_type == wanted),
        };
        kept.map(|k| &k.context)
    }
}

/// A context that passed [`check`]: an object with a `type` that is a non-empty string, within
/// [`Limit::ContextPayloadBytes`].
#[derive(Debug)]
pub(crate) struct Checked {
    pub(crate) context_type: String,
    pub(crate) context: Context,
    bytes: usize,
}

/// Checks a context an app sent.
///
/// # Errors
///
/// `MalformedContext` when its `type` is not a non-empty string, or it is too large.
pub(crate) fn check(context: Context) -> Result<Checked, ChannelError> {
    let context_type = context.0.get("type").and_then(|t| t.as_str());
    let context_type = context_type.filter(|t| !t.is_empty());
    let context_type = context_type
        .ok_or(ChannelError::MalformedContext)?
        .to_owned();
    let bytes = serialized_len(&context);
    Limit::ContextPayloadBytes
        .check(bytes)
        .map_err(|_| ChannelError::MalformedContext)?;
    Ok(Checked {
        context_type,
        context,
        bytes,
    })
}

/// The length of `context` as JSON, counted without building the text.
fn serialized_len(context: &Context) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // Writing a JSON value into a counter cannot fail; a failure counts as too large.
    serde_json::to_writer(&mut count, &context.0).map_or(usize::MAX, |()| count.0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn context(context_type: &str, padding: usize) -> Checked {
        check(Context(
            json!({ "type": context_type, "p": "x".repeat(padding) }),
        ))
        .unwrap()
    }

    #[test]
    fn a_context_needs_a_type() {
        assert!(check(Context(json!({ "type": "fdc3.instrument" }))).is_ok());
        for bad in [
            json!({ "id": 1 }),
            json!({ "type": 7 }),
            json!({ "type": "" }),
            json!("fdc3.instrument"),
        ] {
            assert_eq!(
                check(Context(bad)).unwrap_err(),
                ChannelError::MalformedContext
            );
        }
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "measures a 1 MiB context, slow under Miri; the test step runs it"
    )]
    fn a_context_fits_the_payload_cap() {
        // `{"p":"…","type":"t"}` is 19 bytes around the padding.
        let max = Limit::ContextPayloadBytes.max();
        assert_eq!(context("t", max - 19).bytes, max);
        let over = check(Context(json!({ "type": "t", "p": "x".repeat(max - 18) })));
        assert_eq!(over.unwrap_err(), ChannelError::MalformedContext);
    }

    #[test]
    fn a_channel_keeps_the_latest_of_each_type() {
        let mut channel = Channel::new(Kind::App);
        channel.keep(context("a", 1));
        channel.keep(context("b", 2));
        channel.keep(context("a", 3));
        let p = |c: Option<&Context>| c.map(|c| c.0["p"].as_str().unwrap().len());
        assert_eq!(p(channel.current(None)), Some(3));
        assert_eq!(p(channel.current(Some("b"))), Some(2));
        assert_eq!(channel.current(Some("c")), None);
        assert_eq!(channel.kept.len(), 2);
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "keeps 1 MiB contexts, slow under Miri; the test step runs it"
    )]
    fn the_oldest_types_go_when_a_channel_holds_too_much() {
        let max = Limit::ChannelContextBytes.max();
        let mut channel = Channel::new(Kind::App);
        channel.keep(context("old", 100));
        channel.keep(context("new", max - 200));
        assert!(channel.current(Some("old")).is_some(), "at the cap");
        channel.keep(context("newer", 200));
        assert!(channel.current(Some("old")).is_none());
        assert!(channel.current(Some("new")).is_none());
        assert!(channel.current(Some("newer")).is_some());
        channel.keep(context("full", max - 22));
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
