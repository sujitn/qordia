//! Desks whose modules load from files, as the runtime loads them.

use std::path::Path;

use qordia_manifest::Manifest;
use qordia_modules::Registry;
use qordia_runtime::load_modules;
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use crate::support::{CannedFetch, now};

/// A desk with no apps that lists `modules`.
pub(crate) fn listing(modules: &Value) -> Value {
    json!({"platform": {"id": "d", "name": "D"}, "apps": [], "modules": modules})
}

/// The desk `desk`, its manifest at `at`, with the modules it loads through `fetch` on a runtime
/// at 0.4.1 whose own modules are in `own`, started with `--dev` when `dev` is set, and why the
/// others were left out.
pub(crate) fn load_listed(
    at: &Path,
    desk: &Value,
    fetch: &CannedFetch,
    own: Option<&Path>,
    dev: bool,
) -> (Manifest, Registry, Vec<String>) {
    let location = Url::from_file_path(at).unwrap();
    let manifest = qordia_manifest::parse(desk.to_string().as_bytes(), &location).unwrap();
    let version = Version::new(0, 4, 1);
    let (registry, left_out) = now(load_modules(&manifest, &version, fetch, own, dev));
    (manifest, registry, left_out)
}
