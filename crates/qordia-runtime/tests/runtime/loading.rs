//! Desks and their modules as the runtime loads them, under machine policy.

use std::path::Path;

use qordia_auth::SecretStore;
use qordia_auth::fakes::MemorySecrets;
use qordia_manifest::Manifest;
use qordia_modules::Registry;
use qordia_policy::fakes::FakeSource;
use qordia_policy::{Policies, Read};
use qordia_runtime::{Fetch, ModuleFolders, load_manifest, load_modules, load_policy};
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use crate::support::{CannedFetch, fixture, no_fetch, now};

/// The version of the runtime under test.
pub(crate) const VERSION: Version = Version::new(0, 4, 1);

/// No policy, as on a developer's computer.
pub(crate) fn unmanaged() -> Policies {
    load_policy(&FakeSource(Ok(Read::default())), &VERSION).unwrap()
}

/// The computer's policy `machine`, as the runtime reads it.
pub(crate) fn machine_policy(machine: Value) -> Policies {
    let read = Read {
        machine: Some(machine),
        user: None,
    };
    load_policy(&FakeSource(Ok(read)), &VERSION).unwrap()
}

/// The test desk, `tests/fixtures/qordia.json`, with no policy.
pub(crate) fn fixture_manifest() -> Manifest {
    now(load_manifest(
        &fixture("qordia.json"),
        &unmanaged(),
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
    let loading = load_modules(&manifest, &version, fetch, folders, dev, policies, secrets);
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
