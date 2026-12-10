//! Where telemetry, audit records and crash reports go, and how much telemetry.

use qordia_core::Limit;
use qordia_policy::{AuditDestination, TelemetryMode, TelemetryPolicy};
use qordia_types::audit_event_v1::{AuditPolicy, PolicyLevel};
use serde_json::json;

use crate::support::{levels, machine, url};

const COLLECTOR: &str = "https://otel.acme.example:4318/";

fn sent(mode: TelemetryMode) -> TelemetryPolicy {
    TelemetryPolicy {
        mode,
        endpoint: url(COLLECTOR),
    }
}

#[test]
fn modes_rank_from_off_to_full() {
    use TelemetryMode::{Full, Heartbeat, Metrics, Off};
    assert!(Off < Heartbeat && Heartbeat < Metrics && Metrics < Full);
}

#[test]
fn telemetry_needs_a_mode_and_a_collector() {
    assert_eq!(levels(None, None).telemetry(), None);
    assert_eq!(
        machine(json!({ "TelemetryEndpoint": COLLECTOR })).telemetry(),
        None
    );
    assert_eq!(
        machine(json!({ "TelemetryMode": "full" })).telemetry(),
        None
    );
    let both = |mode| machine(json!({ "TelemetryMode": mode, "TelemetryEndpoint": COLLECTOR }));
    assert_eq!(both("off").telemetry(), None);
    assert_eq!(
        both("metrics").telemetry(),
        Some(sent(TelemetryMode::Metrics))
    );
}

#[test]
fn the_lower_mode_of_the_two_levels_applies() {
    let cases = [
        ("full", "off", None),
        ("full", "heartbeat", Some(sent(TelemetryMode::Heartbeat))),
        ("heartbeat", "full", Some(sent(TelemetryMode::Heartbeat))),
    ];
    for (computer, user, applies) in cases {
        let policies = levels(
            Some(json!({ "TelemetryMode": computer, "TelemetryEndpoint": COLLECTOR })),
            Some(json!({ "TelemetryMode": user })),
        );
        assert_eq!(policies.telemetry(), applies, "{computer} and {user}");
    }
    let user_alone = levels(
        Some(json!({ "TelemetryEndpoint": COLLECTOR })),
        Some(json!({ "TelemetryMode": "full" })),
    );
    assert_eq!(user_alone.telemetry(), Some(sent(TelemetryMode::Full)));
}

#[test]
fn a_mode_that_cannot_be_read_counts_as_off() {
    let policies = machine(json!({ "TelemetryMode": "loud", "TelemetryEndpoint": COLLECTOR }));
    assert_eq!(policies.telemetry(), None);
    let problem = &policies.issues()[0].problem;
    assert_eq!(
        problem,
        "\"loud\" is not off, heartbeat, metrics or full, so it counts as off"
    );
}

#[test]
fn a_collector_that_cannot_be_reached_safely_gets_nothing() {
    for endpoint in [
        "http://otel.acme.example/",
        "https://u:p@otel.acme.example/",
        "nope",
    ] {
        let policies = machine(json!({ "TelemetryMode": "full", "TelemetryEndpoint": endpoint }));
        assert_eq!(policies.telemetry(), None, "{endpoint}");
        assert!(
            policies.issues()[0]
                .problem
                .ends_with("so nothing is sent there")
        );
    }
    let local = "http://localhost:4318/";
    let policies = machine(json!({ "TelemetryMode": "full", "TelemetryEndpoint": local }));
    assert_eq!(policies.telemetry().unwrap().endpoint, url(local));
}

#[test]
fn audit_records_and_crash_reports_go_where_the_computer_says() {
    let set = json!({
        "AuditSinks": ["syslog+tls://siem.acme.example:6514", "syslog+udp://siem:514"],
        "CrashReportUrl": "https://crashes.acme.example/minidump",
    });
    let computer = machine(set.clone());
    let syslog = AuditDestination::Syslog {
        host: "siem.acme.example".to_owned(),
        port: 6514,
        tls: true,
    };
    assert_eq!(computer.audit_destinations(), [&syslog]);
    assert_eq!(computer.issues()[0].path, "machine policy: AuditSinks[1]");
    let crashes = url("https://crashes.acme.example/minidump");
    assert_eq!(computer.crash_report_url(), Some(&crashes));
    let user = levels(None, Some(set));
    assert_eq!(user.audit_destinations(), Vec::<&AuditDestination>::new());
    assert_eq!(user.crash_report_url(), None);
}

#[test]
fn audit_records_go_to_so_many_places_at_most() {
    let most = Limit::AuditDestinations.max();
    let at = |n: usize| format!("syslog+tcp://siem-{n}.acme.example");
    let computer = machine(json!({ "AuditSinks": (0..=most).map(at).collect::<Vec<_>>() }));
    assert_eq!(computer.audit_destinations().len(), most);
    assert_eq!(computer.issues()[0].path, "machine policy: AuditSinks");
    let room = machine(json!({ "AuditSinks": (0..most).map(at).collect::<Vec<_>>() }));
    assert_eq!(
        (room.audit_destinations().len(), room.issues().len()),
        (most, 0)
    );
}

#[test]
fn the_audit_record_names_the_settings_set_and_not_their_values() {
    let policies = levels(
        Some(json!({ "TelemetryMode": "full", "Unknown": 1, "DevToolsEnabled": "no" })),
        Some(json!({ "DevToolsEnabled": false })),
    );
    let expected = AuditPolicy {
        levels: vec![PolicyLevel::Machine, PolicyLevel::User],
        settings: vec!["DevToolsEnabled".into(), "TelemetryMode".into()],
        issues: Some(2),
    };
    assert_eq!(policies.audit(), expected);
    assert_eq!(levels(None, None).audit().issues, None);
}
