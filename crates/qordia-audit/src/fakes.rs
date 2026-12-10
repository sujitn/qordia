//! A sink, records and events for tests in any crate.

use core::time::Duration;
use std::sync::{Arc, Mutex};

use qordia_core::{AppId, Clock, ErrorCode, InstanceId, Timestamp, lock};
use qordia_manifest::ModuleSource;
use qordia_types::audit_event_v1::{
    AuditMachine, AuditPolicy, AuditRecord, AuditService, AuditServiceName, AuditType, PolicyLevel,
};
use qordia_types::state_v1::{DocumentKind, DocumentScope};
use url::Url;

use crate::{
    AuditSink, Auditor, Caller, Context, Event, Failure, Origin, Place, Sealed, Span, Telemetry,
    record,
};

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

    /// The lines it was sent, with their records, in order.
    #[must_use]
    pub fn sealed(&self) -> Vec<Sealed> {
        lock(&self.0).clone()
    }

    /// The types of the records it was sent, in order.
    #[must_use]
    pub fn types(&self) -> Vec<AuditType> {
        lock(&self.0)
            .iter()
            .map(|sealed| sealed.record.type_)
            .collect()
    }
}

/// An auditor on `clock` whose run has begun, and the sink that keeps what it records.
#[must_use]
pub fn recorded(clock: Arc<dyn Clock>) -> (Arc<Auditor>, Arc<RecordedAudit>) {
    let sink = Arc::new(RecordedAudit::default());
    let auditor = Auditor::new(origin(), clock, vec![sink.clone()]);
    auditor.begin();
    (Arc::new(auditor), sink)
}

impl AuditSink for RecordedAudit {
    fn send(&self, sealed: &Sealed) {
        lock(&self.0).push(sealed.clone());
    }

    fn flush(&self, _: Duration) {}
}

/// A telemetry that keeps the spans it is sent.
#[derive(Debug, Default)]
pub struct RecordedTelemetry(Mutex<Vec<Span>>);

impl RecordedTelemetry {
    /// The spans it was sent, in order.
    #[must_use]
    pub fn spans(&self) -> Vec<Span> {
        lock(&self.0).clone()
    }
}

impl Telemetry for RecordedTelemetry {
    fn span(&self, span: Span) {
        lock(&self.0).push(span);
    }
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

/// What the events of [`one_of_each`] are about.
#[derive(Debug)]
pub struct About {
    url: Url,
    policy: AuditPolicy,
    package: ModuleSource,
    folder: ModuleSource,
    app: AppId,
    instance: InstanceId,
}

/// The blotter, and an instance of it.
#[must_use]
pub fn app() -> Option<(AppId, InstanceId)> {
    let app = AppId::parse("blotter").ok()?;
    let instance = InstanceId::parse("6f1c2b1e-8f43-4c1b-9d55-0a1b2c3d4e5f").ok()?;
    Some((app, instance))
}

/// What the events of [`one_of_each`] are about: a desk's manifest, a policy, two modules and the
/// blotter.
#[must_use]
pub fn about() -> Option<About> {
    let (app, instance) = app()?;
    Some(About {
        url: Url::parse("https://desks.acme.example/qordia.json").ok()?,
        policy: AuditPolicy {
            levels: vec![PolicyLevel::Machine],
            settings: vec!["DevToolsEnabled".to_owned()],
            issues: None,
        },
        package: ModuleSource::Package("@qordia/dock".to_owned()),
        folder: ModuleSource::Folder(Url::parse("file:///C:/mods/x/").ok()?),
        app,
        instance,
    })
}

/// One event of each type, failures refused or not allowed.
#[must_use]
pub fn one_of_each(about: &About) -> Vec<Event<'_>> {
    let About {
        url,
        policy,
        app,
        instance,
        ..
    } = about;
    let refused = Failure {
        code: ErrorCode::PermissionDenied,
        reason: "not allowed",
    };
    let mut events = vec![
        Event::PolicyApplied {
            policy,
            refused: None,
        },
        Event::ManifestLoaded {
            url,
            signed_by: Some("desk-key"),
        },
        Event::ManifestRejected {
            url: Some(url),
            why: refused,
        },
        Event::ModuleLoaded {
            id: "qordia.dock",
            version: "1.0.0",
            from: &about.package,
        },
        Event::ModuleRejected {
            id: None,
            from: &about.folder,
            why: refused,
        },
        Event::SignedIn,
        Event::SignedOut,
        Event::SessionLocked,
        Event::SessionExpired,
        Event::PermissionDenied {
            caller: Caller::App(app, instance),
            command: "apps.launch",
            needs: Some("apps.launch"),
            reason: "not granted",
        },
    ];
    events.extend(the_rest(app, instance, refused));
    events
}

fn the_rest<'a>(app: &'a AppId, instance: &'a InstanceId, refused: Failure<'a>) -> Vec<Event<'a>> {
    let place = Place {
        scope: DocumentScope::User,
        kind: DocumentKind::Workspace,
        key: "trading",
    };
    vec![
        Event::AppLaunched(app, instance),
        Event::AppClosed(app, instance),
        Event::BridgeConnected(app),
        Event::BridgeRejected {
            app: None,
            why: Failure {
                code: ErrorCode::Unauthenticated,
                reason: "bad token",
            },
        },
        Event::WorkspacePublished { name: "trading" },
        Event::UpdateApplied {
            from: "0.4.0",
            to: "0.4.1",
        },
        Event::UpdateRejected {
            from: "0.4.0",
            to: "0.5.0",
            why: refused,
        },
        Event::StorageWritten(place),
        Event::StorageDeleted(place),
        Event::StorageRefused {
            place: Some(place),
            code: ErrorCode::PermissionDenied,
        },
    ]
}
