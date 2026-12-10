//! The record each event makes, and what a record never holds.
#![cfg(test)]

mod support;

use std::collections::BTreeSet;

use proptest::prelude::*;
use qordia_audit::fakes::origin;
use qordia_audit::{Caller, Context, Event, Failure, Identity, Place, bare, record};
use qordia_core::{AppId, ErrorCode, InstanceId, Timestamp};
use qordia_manifest::{Integrity, ModuleSource};
use qordia_types::audit_event_v1::{
    AuditDesk, AuditOutcome, AuditPolicy, AuditRecord, AuditType, PolicyLevel,
};
use qordia_types::state_v1::{DocumentKind, DocumentScope};
use support::app;
use url::Url;

const NOW: Timestamp = Timestamp::from_millis(1_765_359_000_123);

fn made(event: &Event<'_>) -> AuditRecord {
    record(&origin(), &Context::default(), NOW, event)
}

fn refused(reason: &str) -> Failure<'_> {
    Failure {
        code: ErrorCode::PermissionDenied,
        reason,
    }
}

/// What the events of [`one_of_each`] are about.
struct About {
    url: Url,
    policy: AuditPolicy,
    package: ModuleSource,
    folder: ModuleSource,
    app: AppId,
    instance: InstanceId,
}

fn about() -> About {
    let (app, instance) = app();
    About {
        url: Url::parse("https://desks.acme.example/qordia.json").unwrap(),
        policy: AuditPolicy {
            levels: vec![PolicyLevel::Machine],
            settings: vec!["DevToolsEnabled".to_owned()],
            issues: None,
        },
        package: ModuleSource::Package("@qordia/dock".to_owned()),
        folder: ModuleSource::Folder(Url::parse("file:///C:/mods/x/").unwrap()),
        app,
        instance,
    }
}

/// One event of each type.
fn one_of_each(about: &About) -> Vec<Event<'_>> {
    let About {
        url,
        policy,
        app,
        instance,
        ..
    } = about;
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
            why: refused("not allowed"),
        },
        Event::ModuleLoaded {
            id: "qordia.dock",
            version: "1.0.0",
            from: &about.package,
        },
        Event::ModuleRejected {
            id: None,
            from: &about.folder,
            why: refused("not allowed"),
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
    events.extend(the_rest(app, instance));
    events
}

fn the_rest<'a>(app: &'a AppId, instance: &'a InstanceId) -> Vec<Event<'a>> {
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
            why: refused("not allowed"),
        },
        Event::StorageWritten(place),
        Event::StorageDeleted(place),
        Event::StorageRefused {
            place,
            code: ErrorCode::PermissionDenied,
        },
    ]
}

#[test]
fn each_type_has_an_event_whose_record_reads_back() {
    let about = about();
    let events = one_of_each(&about);
    let types: BTreeSet<AuditType> = events.iter().map(Event::kind).collect();
    assert_eq!(types.len(), 20, "one event of each type");
    for event in &events {
        let made = made(event);
        assert_eq!(made.type_, event.kind());
        let failed = made.code.is_some();
        assert!(failed || made.reason.is_none(), "{:?}", event.kind());
        let outcome = if failed {
            AuditOutcome::Failure
        } else {
            AuditOutcome::Success
        };
        assert_eq!(made.outcome, outcome, "{:?}", event.kind());
        let json = serde_json::to_string(&made).unwrap();
        assert_eq!(serde_json::from_str::<AuditRecord>(&json).unwrap(), made);
    }
}

#[test]
fn a_record_has_the_time_and_who_recorded_it() {
    let made = made(&Event::SignedOut);
    assert_eq!(made.time, "2025-12-10T09:30:00.123Z");
    assert_eq!(made.machine.name, "TEST-PC");
    let user = made.user.unwrap();
    assert_eq!(user.account.as_deref(), Some("ACME\\tester"));
    assert_eq!((user.id, user.issuer), (None, None));
}

#[test]
fn once_known_the_desk_and_who_signed_in_are_in_every_record() {
    let context = Context {
        desk: Some(AuditDesk {
            id: "acme-trading".to_owned(),
            name: Some("Acme Trading".to_owned()),
        }),
        user: Some(Identity {
            issuer: "https://login.acme.example/".to_owned(),
            id: "u-123".to_owned(),
        }),
    };
    let made = record(&origin(), &context, NOW, &Event::SignedIn);
    assert_eq!(made.desk, context.desk);
    let user = made.user.unwrap();
    assert_eq!(user.id.as_deref(), Some("u-123"));
    assert_eq!(user.issuer.as_deref(), Some("https://login.acme.example/"));
}

#[test]
fn a_service_with_no_account_and_nobody_signed_in_names_no_user() {
    let mut service = origin();
    service.account = None;
    let made = record(&service, &Context::default(), NOW, &Event::SignedOut);
    assert_eq!(made.user, None);
}

#[test]
fn urls_lose_their_user_query_and_fragment() {
    let url = Url::parse("https://jdoe:pw@desks.acme.example/q.json?sig=abc#top").unwrap();
    assert_eq!(bare(&url), "https://desks.acme.example/q.json");
    let file = Url::parse("file:///C:/Desks/q.json").unwrap();
    assert_eq!(bare(&file), "file:///C:/Desks/q.json");
}

#[test]
fn where_a_module_comes_from_loses_the_secrets_of_its_url() {
    let from = |from: ModuleSource| {
        let event = Event::ModuleLoaded {
            id: "acme.tools",
            version: "1.0.0",
            from: &from,
        };
        made(&event).module.unwrap().from.unwrap()
    };
    let url = |raw| Url::parse(raw).unwrap();
    let remote = url("https://me:pw@modules.acme.example/tools/?key=abc");
    assert_eq!(
        from(ModuleSource::Remote(remote)),
        "https://modules.acme.example/tools/"
    );
    let tarball = url("https://npm.acme.example/tools-1.0.0.tgz?token=abc");
    let integrity = Integrity::of(b"tools");
    assert_eq!(
        from(ModuleSource::Pinned { tarball, integrity }),
        "https://npm.acme.example/tools-1.0.0.tgz"
    );
    let folder = ModuleSource::Folder(url("file:///C:/mods/tools/"));
    assert_eq!(from(folder), "file:///C:/mods/tools/");
    let package = "@acme/trading-desk-blotter-integration-module";
    assert_eq!(from(ModuleSource::Package(package.to_owned())), package);
}

#[test]
fn a_reason_is_redacted_and_cut() {
    let reason = "refused access_token=abc and a word of 40 characters 0123456789abcdefghijklmnopqrstuvwxyz0123";
    let event = Event::BridgeRejected {
        app: None,
        why: refused(reason),
    };
    let reason = made(&event).reason.unwrap();
    assert_eq!(
        reason,
        "refused access_token=[redacted] and a word of 40 characters [redacted]"
    );
    let long = "x ".repeat(2000);
    let event = Event::BridgeRejected {
        app: None,
        why: refused(&long),
    };
    assert_eq!(made(&event).reason.unwrap().chars().count(), 1024);
}

proptest! {
    /// A secret given where secrets go, in a URL or a reason, is not in the record's JSON.
    #[test]
    fn no_secret_reaches_a_record(secret in "[A-Za-z0-9]{12}", long in "[A-Za-z0-9]{37,64}") {
        let url = Url::parse(&format!(
            "https://user:{secret}@desks.acme.example/q.json?code={secret}#{secret}"
        )).unwrap();
        let reasons = [
            format!("token: {secret}"),
            format!("code={secret}"),
            format!("{{\"refresh_token\":\"{secret}\"}}"),
            format!("Bearer {long}"),
            format!("cannot load {url}: 403"),
        ];
        for reason in &reasons {
            let event = Event::ManifestRejected { url: Some(&url), why: refused(reason) };
            let json = serde_json::to_string(&made(&event)).unwrap();
            prop_assert!(!json.contains(&secret), "{json}");
            prop_assert!(!json.contains(&long), "{json}");
        }
    }
}
