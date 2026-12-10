//! Reading policy: each setting by name, and what cannot be read.

use std::time::Duration;

use qordia_core::Limit;
use qordia_manifest::LocalMode;
use qordia_policy::{Level, ModuleOrigin, Policies, PolicyError, Read};
use qordia_types::policy_settings::{MACHINE_ONLY, SETTINGS};
use semver::Version;
use serde_json::{Map, Value, json};

use crate::support::{ca, ca_der, levels, machine, module, url};

#[test]
fn a_setting_that_cannot_be_read_counts_as_its_strictest() {
    let unreadable: Map<String, Value> = SETTINGS
        .iter()
        .map(|(name, _)| ((*name).to_owned(), json!({ "not": "a value" })))
        .collect();
    let policies = machine(Value::Object(unreadable));
    assert_eq!(policies.issues().len(), SETTINGS.len());
    assert!(
        policies
            .issues()
            .iter()
            .all(|i| i.path.starts_with("machine policy: "))
    );
    let desk = url("https://desks.acme.example/qordia.json");
    assert!(policies.may_open(&desk).is_err());
    assert!(policies.check_manifest(&desk, b"{}", None).is_err());
    assert!(policies.check_runtime(&Version::new(0, 4, 0)).is_err());
    assert!(!policies.dev(true));
    assert!(policies.check_module(&module("qordia.dock")).is_err());
    assert!(policies.check_module_origin(ModuleOrigin::Package).is_err());
    let tarball = url("https://registry.npmjs.org/@acme/audit/-/audit-1.0.0.tgz");
    assert!(
        policies
            .check_module_origin(ModuleOrigin::Pinned(&tarball))
            .is_err()
    );
    assert_eq!(policies.local_mode(LocalMode::Cache), LocalMode::Memory);
    assert!(
        policies
            .check_state_service(&url("https://state.acme.example/"))
            .is_err()
    );
    assert!(policies.is_managed());
}

#[test]
fn settings_that_cannot_be_read_grant_nothing_and_no_time_offline() {
    let policies = machine(json!({
        "CustomCAs": { "not": "a list" },
        "ClientCertificateIssuers": 7,
        "OfflineGraceMinutes": "soon",
    }));
    assert_eq!(policies.custom_cas(), Vec::<&[u8]>::new());
    assert_eq!(policies.client_certificate_issuers(), Vec::<&str>::new());
    assert_eq!(policies.offline_grace(), Some(Duration::ZERO));
}

#[test]
fn nothing_set_allows_everything() {
    for read in [
        Read::default(),
        Read {
            machine: Some(json!({})),
            user: Some(json!({ "NotASetting": 1 })),
        },
    ] {
        let policies = Policies::parse(&read).unwrap();
        assert!(!policies.is_managed());
        let desk = url("https://anywhere.example/qordia.json");
        assert!(!policies.wants_signature(&desk));
        assert!(policies.check_manifest(&desk, b"{}", None).is_ok());
        assert!(policies.check_runtime(&Version::new(9, 0, 0)).is_ok());
        assert!(policies.dev(true));
        assert!(policies.check_module(&module("acme.audit")).is_ok());
        assert!(policies.check_module_origin(ModuleOrigin::Folder).is_ok());
        assert_eq!(policies.local_mode(LocalMode::Cache), LocalMode::Cache);
        assert_eq!(policies.custom_cas(), Vec::<&[u8]>::new());
        assert_eq!(policies.client_certificate_issuers(), Vec::<&str>::new());
        assert_eq!(policies.offline_grace(), None);
    }
}

#[test]
fn settings_that_grant_come_from_the_computer_only() {
    let user = json!({
        "CustomCAs": [ca()],
        "ClientCertificateIssuers": ["Other CA"],
        "TelemetryEndpoint": "https://otel.other.example/",
        "AuditSinks": ["https://audit.other.example/"],
        "CrashReportUrl": "https://crashes.other.example/",
    });
    let both = levels(
        Some(json!({ "CustomCAs": [ca()], "ClientCertificateIssuers": ["Acme CA"] })),
        Some(user.clone()),
    );
    assert_eq!(both.custom_cas(), [ca_der().as_slice()]);
    assert_eq!(both.client_certificate_issuers(), ["Acme CA"]);
    let mut paths: Vec<&str> = both.issues().iter().map(|i| i.path.as_str()).collect();
    paths.sort_unstable();
    let expected: Vec<String> = MACHINE_ONLY
        .iter()
        .map(|name| format!("user policy: {name}"))
        .collect();
    assert_eq!(paths, expected);
    assert!(
        both.issues()[0]
            .problem
            .contains("only the computer's policy")
    );
    let alone = levels(None, Some(user));
    assert_eq!(alone.custom_cas(), Vec::<&[u8]>::new());
    assert_eq!(alone.client_certificate_issuers(), Vec::<&str>::new());
}

#[test]
fn entries_that_grant_and_cannot_be_read_are_left_out() {
    let policies = machine(json!({
        "CustomCAs": ["not base64!", "", "AQID", format!("  {}  ", ca())],
        "ClientCertificateIssuers": [" ", "Acme CA"],
    }));
    assert_eq!(policies.custom_cas(), [ca_der().as_slice()]);
    assert_eq!(policies.client_certificate_issuers(), ["Acme CA"]);
    let issues: Vec<(&str, &str)> = policies
        .issues()
        .iter()
        .map(|i| (i.path.as_str(), i.problem.as_str()))
        .collect();
    let expected = [
        (
            "machine policy: CustomCAs[0]",
            "it is not base64, so it is left out",
        ),
        (
            "machine policy: CustomCAs[1]",
            "it is not a certificate, so it is left out",
        ),
        (
            "machine policy: CustomCAs[2]",
            "it is not a certificate, so it is left out",
        ),
        (
            "machine policy: ClientCertificateIssuers[0]",
            "it is empty, which every issuer's name contains, so it is left out",
        ),
    ];
    assert_eq!(issues, expected);
}

#[test]
fn the_shortest_offline_grace_wins_and_an_unreadable_one_is_zero() {
    let minutes = |m: u64| Some(Duration::from_mins(m));
    let both = levels(
        Some(json!({ "OfflineGraceMinutes": 480 })),
        Some(json!({ "OfflineGraceMinutes": 60 })),
    );
    assert_eq!(both.offline_grace(), minutes(60));
    let one = levels(None, Some(json!({ "OfflineGraceMinutes": 480 })));
    assert_eq!(one.offline_grace(), minutes(480));
    for unreadable in [
        json!(-1),
        json!(1.5),
        json!("480"),
        json!(43_201),
        json!(u64::from(u32::MAX) + 1),
    ] {
        let policies = machine(json!({ "OfflineGraceMinutes": unreadable }));
        assert_eq!(policies.offline_grace(), Some(Duration::ZERO));
        assert!(policies.issues()[0].problem.contains("counts as 0"));
    }
}

#[test]
fn a_setting_qordia_does_not_have_is_reported_and_ignored() {
    let policies = machine(json!({ "RequireSignedManfest": 1 }));
    let issue = &policies.issues()[0];
    assert_eq!(issue.path, "machine policy: RequireSignedManfest");
    assert!(issue.problem.contains("no such setting"));
    assert!(!policies.wants_signature(&url("https://a.example/qordia.json")));
}

#[test]
fn misspelt_names_hide_no_setting_and_no_problem() {
    let mut policy: Map<String, Value> =
        (0..100).map(|n| (format!("Aaa{n:03}"), json!(1))).collect();
    policy.insert("RequireSignedManifest".to_owned(), json!(true));
    policy.insert("DevToolsEnabled".to_owned(), json!("yes"));
    let policies = machine(Value::Object(policy.clone()));
    let desk = url("https://desks.acme.example/qordia.json");
    assert!(policies.check_manifest(&desk, b"{}", None).is_err());
    assert_eq!(policies.issues().len(), Limit::ManifestIssues.max());
    assert_eq!(policies.issues()[0].path, "machine policy: DevToolsEnabled");

    let user = json!({"AllowedModules": 7});
    let policies = levels(Some(Value::Object(policy)), Some(user));
    assert_eq!(policies.issues()[1].path, "user policy: AllowedModules");
}

#[test]
fn a_flag_is_true_or_false() {
    assert!(machine(json!({ "DevToolsEnabled": true })).dev(true));
    let number = machine(json!({ "DevToolsEnabled": 1 }));
    assert!(!number.dev(true));
    assert!(
        number.issues()[0]
            .problem
            .ends_with("is not true or false, so it counts as disabled")
    );
    let desk = url("https://a.example/qordia.json");
    assert!(machine(json!({ "RequireSignedManifest": 0 })).wants_signature(&desk));
    assert!(!machine(json!({ "RequireSignedManifest": false })).wants_signature(&desk));
}

#[test]
fn an_entry_that_cannot_be_read_is_left_out_of_its_list() {
    let policies = machine(json!({
        "AllowedModules": ["acme.*", 7, "Not An Id", "qordia.dock"],
        "AllowedStateServices": ["http://state.acme.example/", "https://state.acme.example/"],
    }));
    let paths: Vec<&str> = policies.issues().iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "machine policy: AllowedModules[1]",
            "machine policy: AllowedModules[2]",
            "machine policy: AllowedStateServices[0]",
        ]
    );
    assert!(policies.check_module(&module("acme.audit")).is_ok());
    assert!(policies.check_module(&module("qordia.dock")).is_ok());
    assert!(policies.check_module(&module("qordia.launcher")).is_err());
    assert!(
        policies
            .check_state_service(&url("https://state.acme.example/v1"))
            .is_ok()
    );
}

#[test]
#[cfg_attr(miri, ignore = "2001 entries, slow under Miri; the test step runs it")]
fn a_list_keeps_at_most_its_limit_of_entries() {
    let max = Limit::PolicyEntries.max();
    let ids = |count: usize| (0..count).map(|n| format!("acme.m{n}")).collect::<Vec<_>>();
    let full = machine(json!({ "AllowedModules": ids(max) }));
    assert_eq!(full.issues(), []);
    assert!(
        full.check_module(&module(&format!("acme.m{}", max - 1)))
            .is_ok()
    );
    let over = machine(json!({ "AllowedModules": ids(max + 1) }));
    assert!(
        over.issues()[0]
            .problem
            .contains(&format!("over {max} entries"))
    );
    assert!(over.check_module(&module(&format!("acme.m{max}"))).is_err());
}

#[test]
fn an_entry_has_a_size_limit() {
    let max = Limit::PolicyEntryBytes.max();
    let folder = |len: usize| {
        let base = "https://a.example/";
        format!("{base}{}/", "d".repeat(len - base.len() - 1))
    };
    let at_max = folder(max);
    assert_eq!(at_max.len(), max);
    let fits = machine(json!({ "AllowedStateServices": [at_max] }));
    assert_eq!(fits.issues(), []);
    let over = machine(json!({ "AllowedStateServices": [folder(max + 1)] }));
    assert!(
        over.issues()[0]
            .problem
            .contains(&format!("over {max} bytes"))
    );
}

#[test]
fn a_level_that_is_not_an_object_cannot_be_read() {
    let read = Read {
        machine: None,
        user: Some(json!(["DevToolsEnabled"])),
    };
    let error = Policies::parse(&read).unwrap_err();
    assert!(matches!(
        error,
        PolicyError::Unreadable {
            level: Level::User,
            ..
        }
    ));
}
