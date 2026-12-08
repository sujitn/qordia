//! Reading policy: each setting by name, and what cannot be read.

use qordia_core::Limit;
use qordia_manifest::LocalMode;
use qordia_policy::{KEYS, Level, ModuleOrigin, Policies, PolicyError, Read};
use semver::Version;
use serde_json::{Map, Value, json};

use crate::support::{machine, module, url};

#[test]
fn every_setting_in_the_schema_is_known() {
    let schema: Value =
        serde_json::from_str(include_str!("../../../../schemas/policy.v1.json")).unwrap();
    let mut named: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut known = KEYS.to_vec();
    named.sort_unstable();
    known.sort_unstable();
    assert_eq!(named, known);
}

#[test]
fn a_setting_that_cannot_be_read_counts_as_its_strictest() {
    let unreadable: Map<String, Value> = KEYS
        .iter()
        .map(|key| ((*key).to_owned(), json!({ "not": "a value" })))
        .collect();
    let policies = machine(Value::Object(unreadable));
    assert_eq!(policies.issues().len(), KEYS.len());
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
    let policies = machine(Value::Object(policy));
    let desk = url("https://desks.acme.example/qordia.json");
    assert!(policies.check_manifest(&desk, b"{}", None).is_err());
    assert_eq!(policies.issues().len(), Limit::ManifestIssues.max());
    assert_eq!(policies.issues()[0].path, "machine policy: DevToolsEnabled");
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
