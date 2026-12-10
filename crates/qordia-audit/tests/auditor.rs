//! What an auditor gives its sinks.
#![cfg(test)]

use core::num::NonZeroU64;
use core::time::Duration;
use std::sync::{Arc, Mutex};

use qordia_audit::fakes::{RecordedAudit, app, origin};
use qordia_audit::{AuditSink, Auditor, Caller, Event, FIRST, Failure, Identity, Sealed};
use qordia_core::fakes::FakeClock;
use qordia_core::{AppId, ErrorCode, InstanceId, Limit, Timestamp, lock};
use qordia_manifest::ModuleSource;
use qordia_types::audit_event_v1::{AuditDesk, AuditType};
use url::Url;

/// The run of three records in `fixtures/chain/run.ndjson`, which `qordia audit verify` is also
/// tested on, byte for byte.
const FIXTURE: &str = include_str!("fixtures/chain/run.ndjson");

struct Run {
    clock: Arc<FakeClock>,
    sinks: [Arc<RecordedAudit>; 2],
    auditor: Auditor,
}

fn run() -> Run {
    let run = unbegun();
    run.auditor.begin();
    run
}

/// A run whose desk may yet hand over to the one that runs.
fn unbegun() -> Run {
    let clock = Arc::new(FakeClock::new(Timestamp::from_millis(1_765_359_000_123)));
    let sinks = [Arc::default(), Arc::default()];
    let carried = sinks
        .iter()
        .map(|sink: &Arc<RecordedAudit>| Arc::clone(sink) as Arc<dyn AuditSink>);
    let auditor = Auditor::new(origin(), clock.clone(), carried.collect());
    Run {
        clock,
        sinks,
        auditor,
    }
}

fn denied<'a>(app: &'a AppId, instance: &'a InstanceId) -> Event<'a> {
    refused(app, instance, "apps.launch")
}

fn refused<'a>(app: &'a AppId, instance: &'a InstanceId, command: &'a str) -> Event<'a> {
    Event::PermissionDenied {
        caller: Caller::App(app, instance),
        command,
        needs: Some(command),
        reason: "the blotter was not granted it",
    }
}

#[test]
fn every_sink_gets_the_same_lines_in_the_order_of_the_chain() {
    let run = run();
    let url = Url::parse("https://desks.acme.example/qordia.json?sig=abc").unwrap();
    run.auditor.record(&Event::ManifestLoaded {
        url: &url,
        signed_by: Some("desk-key"),
    });
    run.auditor.set_desk(AuditDesk {
        id: "acme-trading".to_owned(),
        name: Some("Acme Trading".to_owned()),
    });
    run.auditor.set_user(Some(Identity {
        issuer: "https://login.acme.example/".to_owned(),
        id: "u-123".to_owned(),
    }));
    run.clock.advance(Duration::from_millis(1500));
    run.auditor.record(&Event::SignedIn);
    run.auditor.set_user(None);
    run.clock.advance(Duration::from_millis(1500));
    run.auditor.record(&Event::SignedOut);

    let [first, second] = &run.sinks;
    let lines = first.lines();
    assert_eq!(lines, second.lines());
    assert_eq!(
        lines.join("\n") + "\n",
        FIXTURE,
        "the chain is no longer {FIXTURE}"
    );
    let records = first.records();
    assert_eq!(records[0].prev.as_deref(), Some(FIRST));
    assert_eq!(records[1].prev, records[0].hash);
    assert_eq!(records[2].seq, Some(2));
    assert_eq!(records[0].desk, None);
    assert_eq!(
        records[1].user.as_ref().unwrap().id.as_deref(),
        Some("u-123")
    );
    assert_eq!(records[2].user.as_ref().unwrap().id, None);
}

#[test]
fn each_module_that_cannot_be_read_is_recorded_on_its_own() {
    let run = run();
    let why = Failure {
        code: ErrorCode::NotFound,
        reason: "the registry has no such package",
    };
    let listed = (0..12).map(|n| ModuleSource::Package(format!("@acme/module-{n}")));
    for from in &listed.collect::<Vec<_>>() {
        run.auditor.record(&Event::ModuleRejected {
            id: None,
            from,
            why,
        });
    }
    assert_eq!(run.sinks[0].records().len(), 12);
}

#[test]
fn what_is_recorded_before_the_run_begins_waits_for_it() {
    let Run { sinks, auditor, .. } = unbegun();
    auditor.record(&Event::SignedIn);
    auditor.record(&Event::SignedOut);
    assert!(
        sinks[0].lines().is_empty(),
        "a desk started again records nothing"
    );
    auditor.begin();
    auditor.record(&Event::SessionLocked);
    let made = [
        AuditType::AuthSignIn,
        AuditType::AuthSignOut,
        AuditType::AuthSessionLocked,
    ];
    assert_eq!(sinks[0].types(), made);
    assert_eq!(sinks[0].records()[0].prev.as_deref(), Some(FIRST));
}

#[test]
fn a_run_that_ends_before_it_begins_still_gives_what_it_held() {
    let Run { sinks, auditor, .. } = unbegun();
    auditor.record(&Event::SignedOut);
    auditor.flush(Duration::ZERO);
    assert_eq!(sinks[0].lines().len(), 1);
}

#[test]
fn past_what_it_holds_the_run_begins_rather_than_lose_a_record() {
    let Run {
        clock,
        sinks,
        auditor,
    } = unbegun();
    let sink = &sinks[0];
    let most = Limit::QueueDepth.max();
    for made in 0..most {
        // Ten a minute, so none is a repeat held back.
        if made % 10 == 0 {
            clock.advance(Duration::from_secs(60));
        }
        assert_eq!(sink.lines().len(), 0, "record {made}");
        auditor.record(&Event::SignedOut);
    }
    assert_eq!(sink.records().len(), most);
    assert_eq!(sink.records()[most - 1].seq, Some(most as u64 - 1));
}

#[test]
fn a_call_refused_again_and_again_is_counted_at_the_end_of_the_minute() {
    let run = run();
    let (app, instance) = app().unwrap();
    for _ in 0..13 {
        run.auditor.record(&denied(&app, &instance));
        run.clock.advance(Duration::from_secs(1));
    }
    let [sink, _] = &run.sinks;
    assert_eq!(sink.lines().len(), 10);
    run.auditor.tick();
    assert_eq!(sink.lines().len(), 10, "the minute is not over");
    run.clock.advance(Duration::from_secs(47));
    run.auditor.tick();
    let records = sink.records();
    assert_eq!(records.len(), 11);
    let counted = &records[10];
    assert_eq!(counted.type_, AuditType::PermissionDenied);
    assert_eq!(counted.count, NonZeroU64::new(3));
    assert_eq!(counted.time, "2025-12-10T09:30:12.123Z", "the last of them");
    assert_eq!(counted.seq, Some(10));
}

#[test]
fn a_call_refused_amid_repeats_of_another_is_never_held_back() {
    let run = run();
    let (app, instance) = app().unwrap();
    for _ in 0..10 {
        run.auditor.record(&denied(&app, &instance));
    }
    run.auditor
        .record(&refused(&app, &instance, "auth.getToken"));
    run.auditor.record(&denied(&app, &instance));
    let [sink, _] = &run.sinks;
    let commands: Vec<String> = sink
        .records()
        .iter()
        .filter_map(|record| record.permission.as_ref()?.command.clone())
        .collect();
    assert_eq!(commands.len(), 11);
    assert_eq!(commands[10], "auth.getToken");
}

#[test]
fn flushing_records_what_was_held_back() {
    let run = run();
    let (app, instance) = app().unwrap();
    for _ in 0..11 {
        run.auditor.record(&denied(&app, &instance));
    }
    run.auditor.flush(Duration::from_secs(1));
    let [sink, _] = &run.sinks;
    let records = sink.records();
    assert_eq!(records.len(), 11);
    assert_eq!(records[10].count, NonZeroU64::new(1));
}

/// A sink that notes in `calls` when the run ends at it, and when it is waited for.
struct Noted {
    name: &'static str,
    calls: Arc<Mutex<Vec<(&'static str, &'static str)>>>,
}

impl AuditSink for Noted {
    fn send(&self, _: &Sealed) {}

    fn end(&self) {
        lock(&self.calls).push(("end", self.name));
    }

    fn flush(&self, _: Duration) {
        lock(&self.calls).push(("wait", self.name));
    }
}

#[test]
fn the_run_ends_at_every_sink_before_any_is_waited_for() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let sink = |name| -> Arc<dyn AuditSink> {
        let calls = Arc::clone(&calls);
        Arc::new(Noted { name, calls })
    };
    let clock = Arc::new(FakeClock::new(Timestamp::from_millis(0)));
    let auditor = Auditor::new(origin(), clock, vec![sink("a"), sink("b")]);
    auditor.flush(Duration::from_secs(2));
    let ended_then_waited = [("end", "a"), ("end", "b"), ("wait", "a"), ("wait", "b")];
    assert_eq!(*lock(&calls), ended_then_waited);
}
