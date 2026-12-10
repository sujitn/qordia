//! Audit records (`schemas/audit-event.v1.json`): what Qordia did that IT may have to account
//! for. An [`Auditor`] makes the record of each [`Event`], seals it into its run's hash chain, and
//! gives the line to every [`AuditSink`]. Spans of what apps ask of the desk go to a
//! [`Telemetry`]; [`Metric`]s are what the desk reads of itself, and a [`Minidump`] what is left
//! of a crash.
//!
//! Domain crate: pure Rust with no I/O. Sinks are adapters.
#![forbid(unsafe_code)]

mod attribute;
mod auditor;
mod chain;
mod crash;
mod event;
mod metrics;
mod record;
mod repeats;
mod shown;
mod telemetry;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use attribute::Attribute;
pub use auditor::{AuditSink, Auditor};
pub use chain::{FIRST, Sealed};
pub use crash::{Crashed, Minidump};
pub use event::{Caller, Event, Failure, Place};
pub use metrics::{Heartbeat, Measure, Metric, ROUND, Rounds, Sample, Value};
pub use record::{Context, Identity, Origin, bare, record};
pub use shown::{shown, shown_manifest};
pub use telemetry::{Span, SpanId, SpanKind, Telemetry, TraceId};
