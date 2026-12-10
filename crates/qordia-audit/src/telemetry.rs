//! Traces: a span of each thing an app asks of the desk, and of each context it gets, with a closed
//! set of attributes, and the port they go through. They name apps and instances, never the user,
//! and hold no context, token or document.

use core::time::Duration;

use qordia_core::{AppId, ErrorCode, InstanceId, Limit, Timestamp};
use sha2::{Digest, Sha256};

/// A trace: 16 bytes, never all zero, as OpenTelemetry has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TraceId([u8; 16]);

/// A span of a trace: 8 bytes, never all zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpanId([u8; 8]);

impl TraceId {
    /// A new trace, from `random`.
    #[must_use]
    pub fn new(random: u128) -> Self {
        Self(nonzero(random.to_be_bytes()))
    }

    /// The trace of an FDC3 `traceId`, so a context and what it leads to are one trace. A UUID,
    /// or 32 hex digits, is its 16 bytes, as a collector shows it; anything else is the first 16
    /// bytes of its SHA-256.
    #[must_use]
    pub fn of_fdc3(trace_id: &str) -> Self {
        Self(match id_bytes(trace_id) {
            Some(bytes) => nonzero(bytes),
            None => nonzero(Sha256::digest(trace_id.as_bytes())),
        })
    }

    /// Its bytes.
    #[must_use]
    pub const fn bytes(self) -> [u8; 16] {
        self.0
    }
}

impl SpanId {
    /// A new span, from the last 8 bytes of `random`.
    #[must_use]
    pub fn new(random: u128) -> Self {
        Self(nonzero(random.to_be_bytes().into_iter().skip(8)))
    }

    /// The span of the message that sent a context, from what the context's metadata says: its
    /// FDC3 `traceId`, the instance that sent it, and when the desk took it. The sender's span and
    /// the span of each app that gets the context work it out alike, whenever it arrives.
    #[must_use]
    pub fn of_context(trace_id: &str, sender: &str, timestamp: &str) -> Self {
        let mut hash = Sha256::new();
        for part in [trace_id, sender, timestamp] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        Self(nonzero(hash.finalize()))
    }

    /// Its bytes.
    #[must_use]
    pub const fn bytes(self) -> [u8; 8] {
        self.0
    }
}

/// The 16 bytes of a UUID, or of 32 hex digits. `None` for anything else.
fn id_bytes(text: &str) -> Option<[u8; 16]> {
    let dash = |at: &usize| text.as_bytes().get(*at) == Some(&b'-');
    let uuid = text.len() == 36 && [8, 13, 18, 23].iter().all(dash);
    if !uuid && text.len() != 32 {
        return None;
    }
    let mut digits = text.chars().filter(|digit| *digit != '-' || !uuid);
    let mut bytes = [0; 16];
    for byte in &mut bytes {
        let (high, low) = (digits.next()?.to_digit(16)?, digits.next()?.to_digit(16)?);
        *byte = u8::try_from(high * 16 + low).ok()?;
    }
    digits.next().is_none().then_some(bytes)
}

/// The first `N` of `bytes`, with the last 1 if all are zero, which collectors refuse.
fn nonzero<const N: usize>(bytes: impl IntoIterator<Item = u8>) -> [u8; N] {
    let mut id = [0; N];
    for (to, from) in id.iter_mut().zip(bytes) {
        *to = from;
    }
    if id.iter().all(|byte| *byte == 0)
        && let Some(last) = id.last_mut()
    {
        *last = 1;
    }
    id
}

/// What a span is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// Something an app asked of the desk, as the desk took it.
    Server,
    /// A context an app got.
    Consumer,
}

/// What a span says of what it is about: one of a closed set of keys, and its value. Apps write
/// channels, context types and intents, so those are cut to [`Limit::IdLength`] characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    key: &'static str,
    value: String,
}

impl Attribute {
    /// The app instance it is of.
    #[must_use]
    pub fn instance(instance: &InstanceId) -> Self {
        let value = instance.to_string();
        Self {
            key: "qordia.instance",
            value,
        }
    }

    /// The channel a context went on.
    #[must_use]
    pub fn channel(channel: &str) -> Self {
        Self::written("fdc3.channel", channel)
    }

    /// The type of a context.
    #[must_use]
    pub fn context_type(kind: &str) -> Self {
        Self::written("fdc3.context_type", kind)
    }

    /// The intent raised.
    #[must_use]
    pub fn intent(intent: &str) -> Self {
        Self::written("fdc3.intent", intent)
    }

    fn written(key: &'static str, value: &str) -> Self {
        let value = Limit::IdLength.cut(value);
        Self { key, value }
    }

    /// Its key in OpenTelemetry.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// Its value.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }
}

/// One timed thing an app did, or had done to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// The trace it is part of.
    pub trace: TraceId,
    /// Its id.
    pub id: SpanId,
    /// The span it follows from, if it is not the first of its trace.
    pub parent: Option<SpanId>,
    /// What it is: the type of an FDC3 message, such as `broadcastRequest`, or a platform
    /// command, such as `windows.move`.
    pub name: String,
    /// What it is of.
    pub kind: SpanKind,
    /// The app or module it is of: its service in the collector.
    pub service: AppId,
    /// When it started.
    pub start: Timestamp,
    /// When it ended.
    pub end: Timestamp,
    /// What it is about.
    pub attributes: Vec<Attribute>,
    /// Why it failed, if it did.
    pub error: Option<ErrorCode>,
}

/// Where spans go: an OpenTelemetry collector. Port. The runtime has one only when policy wants
/// traces.
pub trait Telemetry: Send + Sync {
    /// Takes a finished span. It returns at once, and does not call back. A telemetry that cannot
    /// keep up drops what it has no room for, and says so in its log.
    fn span(&self, span: Span);

    /// The run is ending: it sends what it took without waiting for later tries. It returns at
    /// once.
    fn end(&self) {}

    /// Waits until what it took is sent, for at most `within`.
    fn flush(&self, _within: Duration) {}
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_uuid_or_32_hex_digits_is_the_trace_a_collector_shows() {
        let uuid = TraceId::of_fdc3("5B8EFFF7-9803-8103-D269-B633813FC60C");
        let hex = TraceId::of_fdc3("5b8efff798038103d269b633813fc60c");
        assert_eq!(uuid, hex);
        assert_eq!(uuid.bytes()[..4], [0x5b, 0x8e, 0xff, 0xf7]);
        let other = TraceId::of_fdc3("order-42");
        assert_ne!(other, TraceId::of_fdc3("order-43"));
        assert_eq!(other, TraceId::of_fdc3("order-42"), "the same each time");
        // Dashes count only where a UUID has them.
        let dashed = TraceId::of_fdc3("5b8efff7-98038103d269b633813fc60c");
        assert_ne!(dashed, hex);
        assert_ne!(TraceId::of_fdc3("5b8efff798038103d269b633813fc6xx"), hex);
    }

    #[test]
    fn an_id_of_zeros_is_not_all_zero() {
        let zeros = TraceId::of_fdc3("00000000-0000-0000-0000-000000000000");
        assert_eq!(zeros.bytes()[15], 1);
        assert_eq!(TraceId::new(0).bytes()[15], 1);
        assert_eq!(SpanId::new(0).bytes()[7], 1);
        assert_eq!(SpanId::new(1 << 64).bytes()[7], 1, "its last 8 bytes");
    }

    #[test]
    fn what_apps_write_is_cut() {
        let long = Attribute::channel(&"c".repeat(Limit::IdLength.max() + 1));
        assert_eq!(long.value().chars().count(), Limit::IdLength.max());
    }

    #[test]
    fn the_span_of_a_message_is_the_same_from_what_its_context_says() {
        let at = "2026-12-10T06:30:00.123Z";
        let sent = SpanId::of_context("t1", "b1", at);
        assert_eq!(sent, SpanId::of_context("t1", "b1", at));
        assert_ne!(
            sent,
            SpanId::of_context("t1", "b1", "2026-12-10T06:30:00.124Z")
        );
        // The parts are kept apart, so moving text from one to the next makes another span.
        assert_ne!(SpanId::of_context("t1b", "1", at), sent);
    }

    proptest! {
        #[test]
        fn no_id_is_all_zero(trace_id in "[0-9a-f-]{0,40}|.{0,40}", random: u128) {
            prop_assert_ne!(TraceId::of_fdc3(&trace_id).bytes(), [0; 16]);
            prop_assert_ne!(TraceId::new(random).bytes(), [0; 16]);
            prop_assert_ne!(SpanId::new(random).bytes(), [0; 8]);
        }
    }
}
