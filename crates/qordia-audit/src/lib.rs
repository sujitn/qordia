//! Audit records (`schemas/audit-event.v1.json`): what Qordia did that IT may have to account
//! for. An [`Auditor`] makes the record of each [`Event`], seals it into its run's hash chain, and
//! gives the line to every [`AuditSink`]. Spans of what apps ask of the desk go to a
//! [`Telemetry`].
//!
//! Domain crate: pure Rust with no I/O. Sinks are adapters.
#![forbid(unsafe_code)]

mod auditor;
mod chain;
mod event;
mod record;
mod repeats;
mod telemetry;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use auditor::{AuditSink, Auditor};
pub use chain::{FIRST, Sealed};
pub use event::{Caller, Event, Failure, Place};
pub use record::{Context, Identity, Origin, bare, record};
pub use telemetry::{Attribute, Span, SpanId, SpanKind, Telemetry, TraceId};
