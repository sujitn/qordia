//! A sink and records for tests in any crate.

use core::time::Duration;
use std::sync::Mutex;

use qordia_core::{Timestamp, lock};
use qordia_types::audit_event_v1::{AuditMachine, AuditRecord, AuditService, AuditServiceName};

use crate::{AuditSink, Context, Event, Origin, Sealed, record};

/// A sink that keeps what it is sent.
#[derive(Debug, Default)]
pub struct RecordedAudit(Mutex<Vec<Sealed>>);

impl RecordedAudit {
    /// The lines it was sent, in order.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        lock(&self.0)
            .iter()
            .map(|sealed| sealed.line.clone())
            .collect()
    }

    /// The records it was sent, in order.
    #[must_use]
    pub fn records(&self) -> Vec<AuditRecord> {
        lock(&self.0)
            .iter()
            .map(|sealed| sealed.record.clone())
            .collect()
    }
}

impl AuditSink for RecordedAudit {
    fn send(&self, sealed: &Sealed) {
        lock(&self.0).push(sealed.clone());
    }

    fn flush(&self, _: Duration) {}
}

/// A desk's runtime on a test computer.
#[must_use]
pub fn origin() -> Origin {
    Origin {
        service: AuditService {
            name: AuditServiceName::QordiaRuntime,
            version: "0.0.0".to_owned(),
        },
        machine: AuditMachine {
            name: "TEST-PC".to_owned(),
            os: Some("Windows 11".to_owned()),
        },
        account: Some("ACME\\tester".to_owned()),
    }
}

/// The record of a sign-out at `millis` after the epoch.
#[must_use]
pub fn record_at(millis: u64) -> AuditRecord {
    record(
        &origin(),
        &Context::default(),
        Timestamp::from_millis(millis),
        &Event::SignedOut,
    )
}
