//! The audit records of the documents the service writes and deletes, and of the writes and
//! deletes it refuses: by place, never by document, unsealed, as one line of JSON each.

use std::io::{self, Write};
use std::sync::Arc;
use std::thread;

use qordia_audit::{Context, Event, Identity, Origin, Place as Stored, record};
use qordia_core::{Classify, Clock, Limit};
use qordia_types::audit_event_v1::{
    AuditDesk, AuditMachine, AuditRecord, AuditService, AuditServiceName,
};
use qordia_workspace::{Key, Place};
use tokio::sync::mpsc::{Receiver, Sender, channel};

use crate::refusal::Refusal;

/// Makes the records of the service on this computer.
pub(crate) struct Records {
    origin: Origin,
    /// The sign-in provider of every user.
    issuer: String,
    clock: Arc<dyn Clock>,
    out: Sender<AuditRecord>,
}

/// Who sent a write or a delete, once their token is verified, and the document it names, if it
/// names one as the protocol spells it. A request with no verified token names neither, so that
/// whoever sends one cannot choose what its record says.
pub(crate) struct Asked {
    /// The user's id at the provider (`sub`).
    pub(crate) user: Option<String>,
    pub(crate) document: Option<(Place, Key)>,
}

/// What a request asked to do.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    Write,
    Delete,
}

impl Records {
    /// The records of this computer's service, for users of `issuer`, at the times `clock` says,
    /// sent to `out`.
    pub(crate) fn new(issuer: String, clock: Arc<dyn Clock>, out: Sender<AuditRecord>) -> Self {
        // As `qordia_adapter_audit::origin` names a desk's computer, without the crates for crash
        // dumps, processes and zips that the adapter brings.
        let name = whoami::hostname().unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the computer's name for audit records");
            String::new()
        });
        let origin = Origin {
            service: AuditService {
                name: AuditServiceName::QordiaStateServer,
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            machine: AuditMachine {
                name,
                os: whoami::distro().ok(),
            },
            account: None,
        };
        Self {
            origin,
            issuer,
            clock,
            out,
        }
    }

    /// Records the `change` `asked`, done, or `refused`. It waits while the records before it are
    /// written.
    pub(crate) async fn record(&self, asked: Asked, change: Change, refused: Option<&Refusal>) {
        let place = asked.document.as_ref().and_then(|(place, key)| {
            let (scope, kind) = place.synced()?;
            let key = key.as_str();
            Some(Stored {
                scope,
                kind: kind.into(),
                key,
            })
        });
        let named = "a request is done only at a synced place it names";
        debug_assert!(refused.is_some() || place.is_some(), "{named}");
        let event = match (refused, place, change) {
            (Some(refusal), place, _) => Event::StorageRefused {
                place,
                code: refusal.code(),
            },
            (None, Some(place), Change::Write) => Event::StorageWritten(place),
            (None, Some(place), Change::Delete) => Event::StorageDeleted(place),
            (None, None, _) => return tracing::error!("{named}, so it is not recorded"),
        };
        let desk = asked.document.as_ref().map(|(place, _)| AuditDesk {
            id: place.desk.as_str().to_owned(),
            name: None,
        });
        let user = asked.user.map(|id| Identity {
            issuer: self.issuer.clone(),
            id,
        });
        let context = Context { desk, user };
        let made = record(&self.origin, &context, self.clock.now(), &event);
        if self.out.send(made).await.is_err() {
            tracing::error!("an audit record is lost, as nothing writes them any more");
        }
    }
}

/// Where records go to be written on stdout, one line of JSON each, by a thread of their own, so
/// that a slow reader of stdout holds up only the requests that wait for room in the queue.
///
/// # Errors
///
/// When the thread cannot start.
pub(crate) fn to_stdout() -> io::Result<Sender<AuditRecord>> {
    let (out, records) = channel(Limit::QueueDepth.max());
    let thread = thread::Builder::new().name("qordia-audit-out".to_owned());
    thread.spawn(move || write_lines(records))?;
    Ok(out)
}

/// Writes each of `records` on stdout until no request can send more.
fn write_lines(mut records: Receiver<AuditRecord>) {
    while let Some(record) = records.blocking_recv() {
        let line = serde_json::to_string(&record).map_err(io::Error::from);
        let written = line.and_then(|line| writeln!(io::stdout().lock(), "{line}"));
        if let Err(error) = written {
            tracing::error!(%error, "cannot write an audit record on stdout");
        }
    }
}
