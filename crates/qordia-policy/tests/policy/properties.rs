//! Properties of the decisions: each is what every level allows on its own, so a lower level only
//! narrows; the checks before a fetch agree with the full check; a signature binds its bytes.

use proptest::option;
use proptest::prelude::*;
use proptest::sample::{select, subsequence};
use qordia_manifest::LocalMode;
use qordia_policy::fakes::Signer;
use qordia_policy::{ModuleOrigin, Policies};
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use crate::support::{MANIFEST, ca, levels, module, url};

const DESKS: [&str; 3] = [
    "https://desks.acme.example/trading/qordia.json",
    "https://desks.acme.example/sales/qordia.json",
    "https://other.example/qordia.json",
];
const PLACES: [&str; 3] = [
    "https://desks.acme.example/trading/",
    "https://desks.acme.example/",
    "https://other.example/qordia.json",
];
const MODULES: [&str; 3] = ["qordia.*", "acme.audit", "acme.*"];
const MODULE_IDS: [&str; 3] = ["qordia.dock", "acme.audit", "acme.blotter"];
const SOURCES: [&str; 2] = [
    "https://registry.npmjs.org/@acme/",
    "https://modules.acme.example/audit.tgz",
];
const VERSIONS: [&str; 3] = [">=0.4, <0.6", "<0.4", "*"];

/// An entry of a setting that grants: a certificate, or text that is none.
fn grant() -> impl Strategy<Value = String> {
    prop_oneof![Just(ca()), "[A-Za-z0-9+/]{4}"]
}

fn signers() -> [Signer; 2] {
    [
        Signer::new("one", 1).unwrap(),
        Signer::new("two", 2).unwrap(),
    ]
}

/// A level that may set any setting, from small pools so that levels often agree and differ.
fn level(keys: Vec<String>) -> impl Strategy<Value = Value> {
    let owned = |pool: &[&str]| {
        pool.iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<String>>()
    };
    let list = |pool: Vec<String>| {
        option::of(subsequence(pool.clone(), 0..=pool.len()).prop_map(Value::from)).boxed()
    };
    let one =
        |pool: &[&'static str]| option::of(select(pool.to_vec()).prop_map(Value::from)).boxed();
    let flag = || option::of(any::<bool>().prop_map(Value::from)).boxed();
    let (names, settings): (Vec<&str>, Vec<_>) = [
        ("AllowedManifestUrls", list(owned(&PLACES))),
        ("ManifestSigningKeys", list(keys)),
        ("RequireSignedManifest", flag()),
        ("AllowedRuntimeVersions", one(&VERSIONS)),
        ("DevToolsEnabled", flag()),
        ("AllowedModules", list(owned(&MODULES))),
        ("AllowedModuleRegistries", list(owned(&SOURCES))),
        ("RequireModuleIntegrity", flag()),
        ("StateLocalMode", one(&["cache", "memory"])),
        ("AllowedStateServices", list(owned(&SOURCES))),
    ]
    .into_iter()
    .unzip();
    settings.prop_map(move |values| {
        let set = names.iter().zip(values);
        let set = set.filter_map(|(name, value)| Some(((*name).to_owned(), value?)));
        Value::Object(set.collect())
    })
}

/// The `.jws` files a desk may come with: none, each signer's for each place, and one over
/// other bytes.
fn signatures() -> Vec<Option<Vec<u8>>> {
    let mut all = vec![None];
    for signer in signers() {
        for place in PLACES {
            all.push(Some(signer.sign(MANIFEST, place)));
        }
        all.push(Some(signer.sign(b"{}", PLACES[1])));
    }
    all
}

/// Two levels, a desk and the `.jws` it comes with, if any.
fn case() -> impl Strategy<Value = (Value, Value, &'static str, Option<Vec<u8>>)> {
    let keys: Vec<String> = signers().iter().map(Signer::public_key).collect();
    (
        level(keys.clone()),
        level(keys),
        select(DESKS.to_vec()),
        select(signatures()),
    )
}

/// Every decision, for one desk, module and version, each true when it allows.
fn decide(policies: &Policies, desk: &Url, signature: Option<&[u8]>, pick: usize) -> Vec<bool> {
    let id = module(MODULE_IDS[pick % 3]);
    let source = url(SOURCES[pick % 2]);
    let origin = [
        ModuleOrigin::Own,
        ModuleOrigin::Package,
        ModuleOrigin::Pinned(&source),
    ][pick % 3];
    let version = [Version::new(0, 5, 0), Version::new(0, 3, 0)][pick % 2].clone();
    vec![
        policies.check_manifest(desk, MANIFEST, signature).is_ok(),
        policies.may_open(desk).is_ok(),
        !policies.wants_signature(desk),
        policies.check_runtime(&version).is_ok(),
        policies.dev(true),
        policies.check_module(&id).is_ok(),
        policies.check_module_origin(origin).is_ok(),
        policies.check_state_service(&source).is_ok(),
        policies.local_mode(LocalMode::Cache) == LocalMode::Cache,
    ]
}

proptest! {
    /// Each decision allows what both levels allow alone.
    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn each_decision_is_every_level_deciding_alone(
        (machine, user, desk, signature) in case(),
        pick in 0..6_usize,
    ) {
        let desk = url(desk);
        let decide = |policies: &Policies| decide(policies, &desk, signature.as_deref(), pick);
        let both = decide(&levels(Some(machine.clone()), Some(user.clone())));
        let (alone, other) = (decide(&levels(Some(machine), None)), decide(&levels(None, Some(user))));
        let wanted: Vec<bool> = alone.iter().zip(&other).map(|(a, b)| *a && *b).collect();
        prop_assert_eq!(both, wanted);
    }

    /// What `may_open` refuses no signature opens, and a desk opens unsigned exactly when no
    /// signature is wanted.
    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn the_checks_before_a_fetch_agree_with_the_full_check(
        (machine, user, desk, signature) in case(),
    ) {
        let policies = levels(Some(machine), Some(user));
        let desk = url(desk);
        if policies.check_manifest(&desk, MANIFEST, signature.as_deref()).is_ok() {
            prop_assert!(policies.may_open(&desk).is_ok());
        }
        let unsigned = policies.check_manifest(&desk, MANIFEST, None).is_ok();
        prop_assert_eq!(unsigned, !policies.wants_signature(&desk));
    }

    /// The grace of two levels is the shorter, and a level that sets none leaves the other's.
    #[test]
    fn the_offline_grace_is_the_shortest_any_level_sets(
        machine in option::of(0..=43_200_u32),
        user in option::of(0..=43_200_u32),
    ) {
        let level = |minutes: Option<u32>| Some(minutes.map_or(json!({}), |m| json!({ "OfflineGraceMinutes": m })));
        let grace = levels(level(machine), level(user)).offline_grace();
        let shortest = machine.into_iter().chain(user).min();
        prop_assert_eq!(grace, shortest.map(|m| std::time::Duration::from_mins(u64::from(m))));
    }

    /// Whatever a user's policy sets, the trust granted is the computer's alone.
    #[test]
    fn a_users_policy_grants_no_trust(
        machine in option::of(proptest::collection::vec(grant(), 0..3)),
        user in proptest::collection::vec(grant(), 0..3),
    ) {
        let grants = |list: &[String]| json!({ "CustomCAs": list, "ClientCertificateIssuers": list });
        let machine = machine.map(|list| grants(&list));
        let both = levels(machine.clone(), Some(grants(&user)));
        let alone = levels(machine, None);
        prop_assert_eq!(both.custom_cas(), alone.custom_cas());
        prop_assert_eq!(both.client_certificate_issuers(), alone.client_certificate_issuers());
    }

    /// A signature opens the bytes it signed and no others.
    #[test]
    #[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
    fn a_signature_binds_its_bytes(bytes in proptest::collection::vec(any::<u8>(), 1..64), flip in any::<usize>()) {
        let [signer, _] = signers();
        let policies = levels(Some(json!({ "AllowedManifestUrls": [], "ManifestSigningKeys": [signer.public_key()] })), None);
        let desk = url(DESKS[0]);
        let signature = signer.sign(&bytes, PLACES[0]);
        prop_assert!(policies.check_manifest(&desk, &bytes, Some(&signature)).is_ok());
        let mut changed = bytes.clone();
        let at = flip % changed.len();
        changed[at] ^= 1;
        prop_assert!(policies.check_manifest(&desk, &changed, Some(&signature)).is_err());
    }
}
