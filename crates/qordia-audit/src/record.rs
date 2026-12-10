//! The record an event makes. Only a reason is free text, and it is redacted; every other field
//! is a name, an id or a URL without its secrets, so a record cannot carry a token, a context or
//! a document.

use qordia_core::{AppId, InstanceId, Limit, Timestamp, redact};
use qordia_manifest::ModuleSource;
use qordia_types::audit_event_v1::{
    AuditApp, AuditDesk, AuditMachine, AuditManifest, AuditModule, AuditOutcome, AuditPermission,
    AuditRecord, AuditService, AuditStorage, AuditUpdate, AuditUser, AuditWorkspace,
};
use url::Url;

use crate::event::{Caller, Event, Place};

/// The program that records, and the computer and account it runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The program and its version.
    pub service: AuditService,
    /// The computer.
    pub machine: AuditMachine,
    /// The operating system account it runs as, such as `ACME\jdoe`: desks only.
    pub account: Option<String>,
}

/// Who signed in to the desk, as their identity provider names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The provider (`iss`).
    pub issuer: String,
    /// The provider's id for the user (`sub`).
    pub id: String,
}

/// What the records of a desk share once it is known: the desk, and who signed in to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The desk.
    pub desk: Option<AuditDesk>,
    /// Who signed in, while someone is.
    pub user: Option<Identity>,
}

/// The record of `event`, which happened at `time`, unsealed.
#[must_use]
pub fn record(
    origin: &Origin,
    context: &Context,
    time: Timestamp,
    event: &Event<'_>,
) -> AuditRecord {
    let mut record = AuditRecord {
        time: time.to_iso8601(),
        type_: event.kind(),
        outcome: AuditOutcome::Success,
        code: None,
        count: None,
        reason: None,
        service: origin.service.clone(),
        machine: origin.machine.clone(),
        user: user(origin, context),
        desk: context.desk.clone(),
        app: None,
        module: None,
        manifest: None,
        permission: None,
        policy: None,
        workspace: None,
        update: None,
        storage: None,
        hash: None,
        prev: None,
        seq: None,
    };
    fill(&mut record, event);
    if let Some((code, reason)) = event.failure() {
        record.outcome = AuditOutcome::Failure;
        record.code = Some(code);
        record.reason = reason.map(|reason| Limit::ErrorMessageChars.cut(&redact(reason)));
    }
    record
}

fn user(origin: &Origin, context: &Context) -> Option<AuditUser> {
    let signed_in = context.user.as_ref();
    if origin.account.is_none() && signed_in.is_none() {
        return None;
    }
    Some(AuditUser {
        account: origin.account.clone(),
        id: signed_in.map(|user| user.id.clone()),
        issuer: signed_in.map(|user| user.issuer.clone()),
    })
}

/// Fills in what `event` is about.
fn fill(record: &mut AuditRecord, event: &Event<'_>) {
    match *event {
        Event::PolicyApplied { policy, .. } => record.policy = Some(policy.clone()),
        Event::ManifestLoaded { url, signed_by } => {
            record.manifest = Some(manifest(url, signed_by));
        }
        Event::ManifestRejected { url, .. } => record.manifest = url.map(|url| manifest(url, None)),
        Event::ModuleLoaded { id, version, from } => {
            record.module = Some(module(Some(id), Some(version), Some(from)));
        }
        Event::ModuleRejected { id, from, .. } => {
            record.module = Some(module(id, None, Some(from)));
        }
        Event::PermissionDenied {
            caller,
            command,
            needs,
            ..
        } => refused_call(record, caller, command, needs),
        Event::AppLaunched(app, instance) | Event::AppClosed(app, instance) => {
            record.app = Some(app_of(app, Some(instance)));
        }
        Event::BridgeConnected(app) => record.app = Some(app_of(app, None)),
        Event::BridgeRejected { app, .. } => record.app = app.map(|app| app_of(app, None)),
        Event::WorkspacePublished { name } => {
            let name = name.to_owned();
            record.workspace = Some(AuditWorkspace { name });
        }
        Event::UpdateApplied { from, to } | Event::UpdateRejected { from, to, .. } => {
            let (from, to) = (Some(from.to_owned()), Some(to.to_owned()));
            record.update = Some(AuditUpdate { from, to });
        }
        Event::StorageWritten(place) | Event::StorageDeleted(place) => {
            record.storage = Some(storage(place));
        }
        Event::StorageRefused { place, .. } => record.storage = place.map(storage),
        Event::SignedIn | Event::SignedOut | Event::SessionLocked | Event::SessionExpired => {}
    }
}

fn refused_call(record: &mut AuditRecord, caller: Caller<'_>, command: &str, needs: Option<&str>) {
    match caller {
        Caller::App(app, instance) => record.app = Some(app_of(app, Some(instance))),
        Caller::Module(id) => record.module = Some(module(Some(id), None, None)),
    }
    record.permission = Some(AuditPermission {
        command: Some(command.to_owned()),
        needs: needs.map(str::to_owned),
    });
}

fn manifest(url: &Url, signed_by: Option<&str>) -> AuditManifest {
    AuditManifest {
        url: Some(bare(url)),
        signed_by: signed_by.map(str::to_owned),
    }
}

fn module(id: Option<&str>, version: Option<&str>, from: Option<&ModuleSource>) -> AuditModule {
    AuditModule {
        id: id.map(str::to_owned),
        version: version.map(str::to_owned),
        from: from.map(|from| match from {
            ModuleSource::Package(name) => name.clone(),
            ModuleSource::Folder(url) | ModuleSource::Remote(url) => bare(url),
            ModuleSource::Pinned { tarball, .. } => bare(tarball),
        }),
    }
}

fn app_of(app: &AppId, instance: Option<&InstanceId>) -> AuditApp {
    AuditApp {
        id: app.to_string(),
        instance: instance.map(ToString::to_string),
    }
}

fn storage(place: Place<'_>) -> AuditStorage {
    AuditStorage {
        scope: Some(place.scope),
        kind: Some(place.kind),
        key: Some(place.key.to_owned()),
    }
}

/// `url` without its user, password, query and fragment, where secrets go.
#[must_use]
pub fn bare(url: &Url) -> String {
    let mut bare = url.clone();
    // A URL that cannot have a user, such as a `file:` one, has none to remove.
    bare.set_username("").ok();
    bare.set_password(None).ok();
    bare.set_query(None);
    bare.set_fragment(None);
    bare.into()
}
