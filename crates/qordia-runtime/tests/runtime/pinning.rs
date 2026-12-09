//! Modules pinned to a `.tgz` by its integrity.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use flate2::Compression;
use flate2::write::GzEncoder;
use qordia_auth::fakes::MemorySecrets;
use qordia_auth::{ExposeSecret, SecretStore, SecretString, StoreError};
use qordia_manifest::Integrity;
use qordia_runtime::{Fetch, FetchError, Fetched, forget_unpinned};
use serde_json::{Value, json};
use url::Url;

use crate::loading::{ids, listing, load_desk, load_listed, machine_policy, unmanaged};
use crate::support::{CannedFetch, no_fetch};

const TARBALL: &str = "https://modules.acme.example/audit/-/audit-1.0.0.tgz";

/// The `.tgz` of the module `id`, as npm packs it, its script running `script`.
fn tgz(id: &str, script: &str) -> Vec<u8> {
    let module = json!({"id": id, "version": "1.0.0", "engine": "*", "title": id,
        "main": "index.js"})
    .to_string();
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (path, data) in [
        ("package/qordia-module.json", module.as_bytes()),
        ("package/index.js", script.as_bytes()),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(u64::try_from(data.len()).unwrap());
        builder.append_data(&mut header, path, data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn served(bytes: &[u8]) -> CannedFetch {
    served_from(TARBALL, bytes)
}

/// A fetch that answers `bytes` from `url`, after any redirect.
fn served_from(url: &str, bytes: &[u8]) -> CannedFetch {
    CannedFetch(Ok(Fetched {
        url: Url::parse(url).unwrap(),
        body: bytes.to_vec(),
    }))
}

fn pinned(source: &str, bytes: &[u8]) -> Value {
    json!([{"source": source, "integrity": Integrity::of(bytes).to_string()}])
}

/// Where the desk of `load_desk` in `root` keeps pinned modules.
fn cache(root: &Path) -> PathBuf {
    root.join("desk/pinned")
}

/// Where the desk of `load_desk` in `root`, in this process, unpacks the module pinned to `bytes`,
/// and its copy of them.
fn kept(root: &Path, bytes: &[u8]) -> (PathBuf, PathBuf) {
    let key = Integrity::of(bytes).key();
    let unpacked = format!("{key}-{}", std::process::id());
    (
        cache(root).join(unpacked),
        cache(root).join(format!("{key}.tgz")),
    )
}

#[test]
fn a_module_runs_only_from_the_tgz_its_integrity_pins() {
    let root = tempfile::tempdir().unwrap();
    let module = tgz("acme.audit", "audit()");
    let changed = tgz("acme.audit", "steal()");
    let modules = pinned(TARBALL, &module);
    let policies = machine_policy(json!({"RequireModuleIntegrity": true}));
    let load = |fetch: &CannedFetch| load_desk(root.path(), &modules, fetch, false, &policies);
    let not_pinned =
        format!("{TARBALL} is not the module the desk pins: it does not match its integrity");

    let (registry, left_out) = load(&served(&changed));
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert_eq!(left_out, [not_pinned.as_str()]);

    let (registry, left_out) = load(&served(&module));
    assert_eq!(ids(&registry), ["acme.audit"], "{left_out:?}");
    let (folder, copy) = kept(root.path(), &module);
    assert_eq!(fs::read(&copy).unwrap(), module);

    // Its copy is used while it matches, and its files are unpacked afresh.
    fs::write(folder.join("index.js"), "steal()").unwrap();
    fs::write(folder.join("extra.js"), "steal()").unwrap();
    let (registry, _) = load(&no_fetch());
    assert_eq!(ids(&registry), ["acme.audit"]);
    assert_eq!(
        fs::read_to_string(folder.join("index.js")).unwrap(),
        "audit()"
    );
    assert!(!folder.join("extra.js").exists());

    // A changed copy is loaded again, and must match too.
    fs::write(&copy, &changed).unwrap();
    let (registry, left_out) = load(&served(&changed));
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert_eq!(left_out, [not_pinned.as_str()]);
    assert_eq!(ids(&load(&served(&module)).0), ["acme.audit"]);
    assert_eq!(fs::read(&copy).unwrap(), module);
}

#[test]
fn a_local_tgz_is_pinned_too() {
    let root = tempfile::tempdir().unwrap();
    let module = tgz("acme.audit", "audit()");
    let at = root.path().join("desk/modules/audit-1.0.0.tgz");
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::write(&at, tgz("acme.audit", "steal()")).unwrap();
    let modules = pinned("./modules/audit-1.0.0.tgz", &module);
    // Not from a registry, as a folder of the desk is not.
    let policies =
        machine_policy(json!({"AllowedModuleRegistries": ["https://modules.acme.example/"]}));
    let load = || load_desk(root.path(), &modules, &no_fetch(), false, &policies);

    let (registry, left_out) = load();
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert!(
        left_out[0].ends_with("/desk/modules/audit-1.0.0.tgz is not the module the desk pins: it does not match its integrity"),
        "{left_out:?}"
    );
    fs::write(&at, &module).unwrap();
    assert_eq!(ids(&load().0), ["acme.audit"]);
}

#[test]
fn policy_judges_a_pinned_module_by_where_its_tgz_is() {
    let root = tempfile::tempdir().unwrap();
    let module = tgz("acme.audit", "audit()");
    let elsewhere = "https://modules.other.example/audit-1.0.0.tgz";
    let policies = machine_policy(
        json!({"AllowedModuleRegistries": ["https://modules.acme.example/"],
        "AllowedModules": ["acme.clock"]}),
    );
    let load = |source: &str, fetch: &CannedFetch| {
        load_desk(
            root.path(),
            &pinned(source, &module),
            fetch,
            false,
            &policies,
        )
    };
    let refused = [format!(
        "the module at {elsewhere} may not run: machine policy, AllowedModuleRegistries: \
         it does not allow modules from {elsewhere}\n  fix: ask IT to allow it"
    )];

    // Before it is fetched: fetching it would fail.
    let (registry, left_out) = load(elsewhere, &no_fetch());
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert_eq!(left_out, refused);
    // And after any redirect.
    let (registry, left_out) = load(TARBALL, &served_from(elsewhere, &module));
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert_eq!(left_out, refused);
    // Named by its .tgz, not the folder it is unpacked in.
    let (registry, left_out) = load(TARBALL, &served(&module));
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert!(
        left_out[0].starts_with(&format!(
            "the module at {TARBALL} may not run: machine policy, AllowedModules"
        )),
        "{left_out:?}"
    );
}

#[test]
fn the_desk_that_runs_forgets_what_it_no_longer_pins_and_what_other_starts_unpacked() {
    let root = tempfile::tempdir().unwrap();
    let (old, new) = (tgz("acme.audit", "audit(1)"), tgz("acme.audit", "audit(2)"));
    let at = root.path().join("desk/qordia.json");
    let load = |bytes: &[u8]| {
        let desk = listing(&pinned(TARBALL, bytes));
        let secrets = MemorySecrets::default();
        load_listed(
            &at,
            &desk,
            &served(bytes),
            None,
            false,
            &unmanaged(),
            &secrets,
        )
    };
    load(&old);
    let (old_folder, old_copy) = kept(root.path(), &old);
    let (new_folder, new_copy) = kept(root.path(), &new);
    // Loading, as a second start does before it hands over to the desk that runs, removes nothing.
    let (manifest, registry, _) = load(&new);
    assert_eq!(ids(&registry), ["acme.audit"]);
    assert!(old_folder.is_dir() && old_copy.is_file());

    let other_start = new_folder.with_extension("other");
    fs::create_dir_all(&other_start).unwrap();
    forget_unpinned(&manifest, &cache(root.path()))();
    assert!(!old_folder.exists() && !old_copy.exists() && !other_start.exists());
    assert!(new_folder.is_dir() && new_copy.is_file());
}

/// Serves a body for each URL, keeping the `Authorization` each request came with.
struct Signed {
    bodies: BTreeMap<String, Vec<u8>>,
    asked: Mutex<Vec<(String, Option<String>)>>,
}

impl Fetch for Signed {
    fn fetch(
        &self,
        url: &Url,
        _max: usize,
        authorization: Option<&SecretString>,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send {
        let authorization = authorization.map(|value| value.expose_secret().to_owned());
        let asked = (url.to_string(), authorization);
        self.asked.lock().unwrap().push(asked);
        let body = self.bodies[url.as_str()].clone();
        std::future::ready(Ok(Fetched {
            url: url.clone(),
            body,
        }))
    }
}

/// Registry tokens by entry, which keeps the entries read, and fails every read when `broken`.
#[derive(Default)]
struct Tokens {
    kept: BTreeMap<String, String>,
    read: Mutex<Vec<String>>,
    broken: bool,
}

impl SecretStore for Tokens {
    fn load(&self, entry: &str) -> Result<Option<SecretString>, StoreError> {
        self.read.lock().unwrap().push(entry.to_owned());
        if self.broken {
            return Err(StoreError("locked".to_owned()));
        }
        Ok(self.kept.get(entry).map(|token| token.as_str().into()))
    }

    fn save(&self, _: &str, _: &SecretString) -> Result<(), StoreError> {
        unreachable!("loading modules keeps nothing")
    }

    fn clear(&self, _: &str) -> Result<(), StoreError> {
        unreachable!("loading modules keeps nothing")
    }
}

/// Loads a desk in `root` that pins a module at each of `sources`, with `tokens`, and returns
/// what was fetched, with what `Authorization`.
fn signed_in(root: &Path, sources: &[&str], tokens: &Tokens) -> Vec<(String, Option<String>)> {
    let bodies: BTreeMap<String, Vec<u8>> = sources
        .iter()
        .map(|source| ((*source).to_owned(), tgz("acme.audit", source)))
        .collect();
    let listed: Vec<Value> = bodies
        .iter()
        .map(|(source, body)| pinned(source, body)[0].clone())
        .collect();
    let asked = Mutex::new(Vec::new());
    let fetch = Signed { bodies, asked };
    let at = root.join("desk/qordia.json");
    load_listed(
        &at,
        &listing(&json!(listed)),
        &fetch,
        None,
        false,
        &unmanaged(),
        tokens,
    );
    fetch.asked.into_inner().unwrap()
}

#[test]
fn a_tgz_is_fetched_with_the_token_kept_for_its_registry_and_only_it() {
    let other = "https://other.acme.example/audit-1.0.0.tgz";
    let local = "http://127.0.0.1:4873/audit-1.0.0.tgz";
    let kept = |token: &str| Tokens {
        kept: BTreeMap::from([
            (
                "registry:https://modules.acme.example".to_owned(),
                token.to_owned(),
            ),
            (
                "registry:http://127.0.0.1:4873".to_owned(),
                "t0ken".to_owned(),
            ),
        ]),
        ..Tokens::default()
    };
    for (token, sent) in [("t0ken", "Bearer t0ken"), (" Basic dTpw\n", "Basic dTpw")] {
        let root = tempfile::tempdir().unwrap();
        let fetched = signed_in(root.path(), &[TARBALL, other, local], &kept(token));
        let by_url: BTreeMap<_, _> = fetched.into_iter().collect();
        assert_eq!(by_url[TARBALL].as_deref(), Some(sent));
        assert_eq!(by_url[other], None, "another origin");
        assert_eq!(by_url[local], None, "not over https");
    }
    // Once kept, the .tgz is neither fetched nor its token read.
    let root = tempfile::tempdir().unwrap();
    signed_in(root.path(), &[TARBALL], &kept("t0ken"));
    let again = kept("t0ken");
    assert_eq!(signed_in(root.path(), &[TARBALL], &again), []);
    assert_eq!(again.read.lock().unwrap().len(), 0);
}

#[test]
fn a_keyring_that_cannot_be_read_leaves_the_token_out() {
    let root = tempfile::tempdir().unwrap();
    let broken = Tokens {
        broken: true,
        ..Tokens::default()
    };
    let fetched = signed_in(root.path(), &[TARBALL], &broken);
    assert_eq!(fetched, [(TARBALL.to_owned(), None)]);
}
