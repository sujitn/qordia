//! Desks and their modules as the runtime loads them, under machine policy.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use qordia_audit::Auditor;
use qordia_audit::fakes::origin;
use qordia_auth::SecretStore;
use qordia_auth::fakes::MemorySecrets;
use qordia_core::Timestamp;
use qordia_core::fakes::FakeClock;
use qordia_manifest::Manifest;
use qordia_modules::Registry;
use qordia_policy::fakes::FakeSource;
use qordia_policy::{Policies, Read};
use qordia_runtime::{
    Fetch, Fetched, ManifestSource, ModuleFolders, Oversight, admit_runtime, load_manifest,
    load_modules, manifest_bytes, read_policy,
};
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use crate::support::{CannedFetch, fixture, fixture_path, no_fetch, now};

/// The version of the runtime under test.
pub(crate) const VERSION: Version = Version::new(0, 4, 1);

/// An auditor that keeps no records, for tests that do not look at them.
pub(crate) fn unaudited() -> &'static Auditor {
    static AUDIT: LazyLock<Auditor> = LazyLock::new(|| {
        let clock = Arc::new(FakeClock::new(Timestamp::from_millis(0)));
        Auditor::new(origin(), clock, Vec::new())
    });
    &AUDIT
}

/// `policies`, and an auditor that keeps no records.
pub(crate) fn overseen(policies: &Policies) -> Oversight<'_> {
    Oversight {
        policies,
        audit: unaudited(),
    }
}

/// No policy, as on a developer's computer.
pub(crate) fn unmanaged() -> Policies {
    let read = read_policy(&FakeSource(Ok(Read::default())));
    admit_runtime(read, &VERSION, unaudited()).unwrap()
}

/// The computer's policy `machine`, as the runtime reads it.
pub(crate) fn machine_policy(machine: Value) -> Policies {
    let read = Read {
        machine: Some(machine),
        user: None,
    };
    admit_runtime(read_policy(&FakeSource(Ok(read))), &VERSION, unaudited()).unwrap()
}

/// The test desk, `tests/fixtures/qordia.json`, with no policy.
pub(crate) fn fixture_manifest() -> Manifest {
    now(load_manifest(
        &fixture("qordia.json"),
        overseen(&unmanaged()),
        &no_fetch(),
    ))
    .unwrap()
}

/// A desk with no apps that lists `modules`.
pub(crate) fn listing(modules: &Value) -> Value {
    json!({"platform": {"id": "d", "name": "D"}, "apps": [], "modules": modules})
}

/// The desk `desk`, its manifest at `at`, with the modules it loads through `fetch` on a runtime
/// at [`VERSION`] whose own modules are in `own`, started with `--dev` when `dev` is set, under
/// `policies`, and why the others were left out. Pinned modules are kept in `pinned` beside it.
pub(crate) fn load_listed(
    at: &Path,
    desk: &Value,
    fetch: &impl Fetch,
    own: Option<&Path>,
    dev: bool,
    policies: &Policies,
    secrets: &dyn SecretStore,
) -> (Manifest, Registry, Vec<String>) {
    let location = Url::from_file_path(at).unwrap();
    let manifest = qordia_manifest::parse(desk.to_string().as_bytes(), &location).unwrap();
    let version = VERSION;
    let pinned = at.with_file_name("pinned");
    let folders = ModuleFolders {
        own,
        pinned: Some(&pinned),
    };
    let overseen = overseen(policies);
    let loading = load_modules(&manifest, &version, fetch, folders, dev, overseen, secrets);
    let (registry, left_out) = now(loading);
    (manifest, registry, left_out)
}

/// Writes the module `id`, for runtimes `engine`, into the folder `at` in `root`.
pub(crate) fn write_module(root: &Path, at: &str, id: &str, engine: &str) {
    let folder = root.join(at);
    std::fs::create_dir_all(&folder).unwrap();
    let module = json!({"id": id, "version": "1.0.0", "engine": engine, "title": id,
        "main": "index.js"});
    std::fs::write(folder.join("qordia-module.json"), module.to_string()).unwrap();
}

/// What a desk in `root/desk` that lists `modules` loads, as [`load_listed`] does, with its
/// runtime's own modules in `root/runtime`.
pub(crate) fn load_desk(
    root: &Path,
    modules: &Value,
    fetch: &CannedFetch,
    dev: bool,
    policies: &Policies,
) -> (Registry, Vec<String>) {
    let (at, own) = (root.join("desk/qordia.json"), root.join("runtime"));
    let desk = listing(modules);
    let secrets = MemorySecrets::default();
    let (_, registry, left_out) =
        load_listed(&at, &desk, fetch, Some(&own), dev, policies, &secrets);
    (registry, left_out)
}

pub(crate) fn ids(registry: &Registry) -> Vec<String> {
    let loaded = registry.modules().iter();
    loaded.map(|l| l.module.id.to_string()).collect()
}

/// What [`manifest_bytes`] reads of `source`, under `policies`, through `fetch`.
fn read(source: &ManifestSource, policies: &Policies, fetch: &CannedFetch) -> Vec<u8> {
    now(manifest_bytes(source, policies, fetch)).unwrap()
}

/// Why [`manifest_bytes`] reads nothing of `source`, under `policies`, through `fetch`.
fn refused(source: &ManifestSource, policies: &Policies, fetch: &CannedFetch) -> String {
    now(manifest_bytes(source, policies, fetch))
        .unwrap_err()
        .to_string()
}

#[test]
fn diagnostics_read_a_manifest_only_where_a_desk_may_open() {
    let source = |url: &str| ManifestSource::Url {
        url: Url::parse(url).unwrap(),
        from_link: false,
    };
    let local = read(&fixture("qordia.json"), &unmanaged(), &no_fetch());
    let as_written = std::fs::read(fixture_path("qordia.json")).unwrap();
    assert_eq!(local, as_written);

    let policies = machine_policy(json!({"AllowedManifestUrls": ["https://desks.example/"]}));
    let desk = "https://desks.example/q.json";
    let elsewhere = "https://elsewhere.example/q.json";
    let not_allowed = refused(&source(elsewhere), &policies, &no_fetch());
    assert!(not_allowed.contains("AllowedManifestUrls"), "{not_allowed}");
    let redirected = CannedFetch(Ok(Fetched {
        url: Url::parse(elsewhere).unwrap(),
        body: as_written,
    }));
    let not_allowed = refused(&source(desk), &policies, &redirected);
    assert!(not_allowed.contains(elsewhere), "{not_allowed}");
}
