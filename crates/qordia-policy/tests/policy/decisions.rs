//! What policy decides: each level is asked, and all must allow.

use qordia_manifest::LocalMode;
use qordia_policy::fakes::Signer;
use qordia_policy::{Level, ModuleOrigin};
use semver::Version;
use serde_json::json;

use crate::support::{MANIFEST, levels, machine, module, refusal, url};

const TRADING: &str = "https://desks.acme.example/trading/";

fn signer(seed: u8) -> Signer {
    Signer::new("acme-2026", seed).unwrap()
}

#[test]
fn the_runtime_must_be_a_version_policy_allows() {
    let policies = machine(json!({ "AllowedRuntimeVersions": ">=0.4, <0.6" }));
    assert!(policies.check_runtime(&Version::new(0, 5, 2)).is_ok());
    assert!(
        policies
            .check_runtime(&Version::parse("0.6.0-beta.1").unwrap())
            .is_err()
    );
    assert!(
        policies
            .check_runtime(&Version::parse("0.5.0-beta.1").unwrap())
            .is_ok()
    );
    let refused = refusal(policies.check_runtime(&Version::new(0, 3, 9)));
    assert_eq!(
        (refused.level, refused.key),
        (Level::Machine, "AllowedRuntimeVersions")
    );
    assert!(
        refused.problem.contains("this is 0.3.9"),
        "{}",
        refused.problem
    );
}

#[test]
#[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
fn a_desk_opens_from_an_allowed_place_or_with_a_trusted_signature() {
    let key = signer(7);
    let policies = machine(json!({
        "AllowedManifestUrls": [TRADING],
        "ManifestSigningKeys": [key.public_key()],
    }));
    let inside = url("https://desks.acme.example/trading/qordia.json");
    let outside = url("https://desks.acme.example/sales/qordia.json");
    assert!(!policies.wants_signature(&inside));
    let unchecked = policies.check_manifest(&inside, MANIFEST, None);
    assert_eq!(unchecked.unwrap(), None);
    assert!(policies.wants_signature(&outside));
    assert!(policies.may_open(&outside).is_ok());
    let signed = key.sign(MANIFEST, "https://desks.acme.example/sales/");
    let checked = policies.check_manifest(&outside, MANIFEST, Some(&signed));
    assert_eq!(checked.unwrap().as_deref(), Some("acme-2026"));
    let refused = refusal(policies.check_manifest(&outside, MANIFEST, None));
    assert_eq!(refused.key, "AllowedManifestUrls");
    assert!(
        refused.problem.ends_with("and it is not signed"),
        "{}",
        refused.problem
    );
}

#[test]
#[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
fn a_signature_counts_only_for_its_place_its_key_and_these_bytes() {
    let (key, stranger) = (signer(7), Signer::new("other", 9).unwrap());
    let policies = machine(json!({
        "AllowedManifestUrls": [],
        "ManifestSigningKeys": [key.public_key()],
    }));
    let desk = url("https://desks.acme.example/sales/qordia.json");
    let why = |signature: &[u8], bytes: &[u8]| {
        refusal(policies.check_manifest(&desk, bytes, Some(signature))).problem
    };
    let elsewhere = key.sign(MANIFEST, TRADING);
    assert!(
        why(&elsewhere, MANIFEST)
            .contains("its signature is for https://desks.acme.example/trading/")
    );
    let here = key.sign(MANIFEST, "https://desks.acme.example/");
    assert!(why(&here, b"{\"platform\":{\"id\":\"evil\"}}").contains("does not match"));
    let untrusted = stranger.sign(MANIFEST, "https://desks.acme.example/");
    assert!(why(&untrusted, MANIFEST).contains("the key other"));
    assert!(why(b"garbage", MANIFEST).contains("cannot be used"));
    assert!(
        policies
            .check_manifest(&desk, MANIFEST, Some(&here))
            .is_ok()
    );
}

#[test]
#[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
fn a_level_that_requires_signatures_ignores_its_places() {
    let key = signer(7);
    let policies = machine(json!({
        "AllowedManifestUrls": [TRADING],
        "RequireSignedManifest": true,
        "ManifestSigningKeys": [key.public_key()],
    }));
    let desk = url("https://desks.acme.example/trading/qordia.json");
    let refused = refusal(policies.check_manifest(&desk, MANIFEST, None));
    assert_eq!(refused.key, "RequireSignedManifest");
    let signed = key.sign(MANIFEST, TRADING);
    assert!(
        policies
            .check_manifest(&desk, MANIFEST, Some(&signed))
            .is_ok()
    );
}

/// The user's keys cannot open what the machine's places leave out: each level decides alone.
#[test]
#[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
fn a_lower_level_key_does_not_open_what_a_higher_level_refuses() {
    let key = signer(7);
    let policies = levels(
        Some(json!({ "AllowedManifestUrls": [TRADING] })),
        Some(json!({ "ManifestSigningKeys": [key.public_key()] })),
    );
    let desk = url("https://desks.acme.example/sales/qordia.json");
    let signed = key.sign(MANIFEST, "https://desks.acme.example/sales/");
    let refused = refusal(policies.check_manifest(&desk, MANIFEST, Some(&signed)));
    assert_eq!(
        (refused.level, refused.key),
        (Level::Machine, "AllowedManifestUrls")
    );
    assert!(
        refused.problem.contains("which it does not trust"),
        "{}",
        refused.problem
    );
    let before = refusal(policies.may_open(&desk));
    assert!(before.problem.contains("trusts no key"));
}

#[test]
fn the_user_level_narrows_the_machine_level() {
    let policies = levels(
        Some(json!({ "AllowedModules": ["acme.*", "qordia.*"], "DevToolsEnabled": true })),
        Some(json!({ "AllowedModules": ["acme.*"], "StateLocalMode": "memory" })),
    );
    assert!(policies.check_module(&module("acme.audit")).is_ok());
    let refused = refusal(policies.check_module(&module("qordia.dock")));
    assert_eq!(
        (refused.level, refused.key),
        (Level::User, "AllowedModules")
    );
    assert!(policies.check_module(&module("acmex.audit")).is_err());
    assert!(policies.check_module(&module("acme")).is_err());
    assert!(policies.dev(true));
    assert!(!policies.dev(false));
    assert_eq!(policies.local_mode(LocalMode::Cache), LocalMode::Memory);
}

#[test]
fn modules_load_only_from_where_policy_allows() {
    let registry = url("https://registry.npmjs.org/@acme/audit/-/audit-1.0.0.tgz");
    let elsewhere = url("https://modules.evil.example/audit-1.0.0.tgz");
    let pinned_only = machine(json!({ "RequireModuleIntegrity": true }));
    for origin in [ModuleOrigin::Own, ModuleOrigin::Pinned(&elsewhere)] {
        assert!(
            pinned_only.check_module_origin(origin).is_ok(),
            "{origin:?}"
        );
    }
    for origin in [
        ModuleOrigin::Package,
        ModuleOrigin::Folder,
        ModuleOrigin::Remote(&registry),
    ] {
        let refused = refusal(pinned_only.check_module_origin(origin));
        assert_eq!(refused.key, "RequireModuleIntegrity", "{origin:?}");
    }
    let registries =
        machine(json!({ "AllowedModuleRegistries": ["https://registry.npmjs.org/@acme/"] }));
    assert!(
        registries
            .check_module_origin(ModuleOrigin::Pinned(&registry))
            .is_ok()
    );
    let local = url("file:///C:/desks/fx/modules/audit-1.0.0.tgz");
    for origin in [ModuleOrigin::Package, ModuleOrigin::Pinned(&local)] {
        assert!(registries.check_module_origin(origin).is_ok(), "{origin:?}");
    }
    let refused = refusal(registries.check_module_origin(ModuleOrigin::Remote(&elsewhere)));
    assert_eq!(refused.key, "AllowedModuleRegistries");
}

#[test]
fn a_state_service_must_be_allowed() {
    let policies = machine(json!({ "AllowedStateServices": ["https://state.acme.example/"] }));
    assert!(
        policies
            .check_state_service(&url("https://state.acme.example/v1/"))
            .is_ok()
    );
    let refused = refusal(policies.check_state_service(&url("https://state.evil.example/")));
    assert_eq!(refused.key, "AllowedStateServices");
}
