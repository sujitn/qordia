//! Desks and modules as machine policy lets them open and run.

use std::future::Future;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use qordia_core::lock;
use qordia_manifest::{LocalMode, Manifest};
use qordia_policy::fakes::{FakeSource, Signer};
use qordia_policy::{Level, Policies, PolicyError, Read};
use qordia_runtime::{
    Fetch, FetchError, Fetched, ManifestSource, admit_runtime, load_manifest, read_policy,
};
use serde_json::{Value, json};
use url::Url;

use crate::loading::{VERSION, ids, load_desk, machine_policy, overseen, unaudited, write_module};
use crate::support::{CannedFetch, fixture_path, no_fetch, now, sign_in_settings};

const DESK: &str = "https://desks.example/trading/qordia.json";

const SIGNATURE: &str = "https://desks.example/trading/qordia.json.jws";

/// Answers each URL it has an answer for, 404 for any other, and records every URL asked for.
#[derive(Default)]
struct Served {
    answers: Vec<(Url, Result<Fetched, FetchError>)>,
    asked: Mutex<Vec<String>>,
}

impl Served {
    /// Serves `body` at `url`.
    fn page(self, url: &str, body: &[u8]) -> Self {
        self.redirect(url, url, body)
    }

    /// Serves `body` at `url` as if from `to`, where it redirects.
    fn redirect(self, url: &str, to: &str, body: &[u8]) -> Self {
        let to = Url::parse(to).unwrap();
        self.answer(
            url,
            Ok(Fetched {
                url: to,
                body: body.to_vec(),
            }),
        )
    }

    fn answer(mut self, url: &str, answer: Result<Fetched, FetchError>) -> Self {
        self.answers.push((Url::parse(url).unwrap(), answer));
        self
    }

    fn asked(&self) -> Vec<String> {
        lock(&self.asked).clone()
    }
}

impl Fetch for Served {
    fn fetch(
        &self,
        url: &Url,
        _max: usize,
        _authorization: Option<&qordia_auth::SecretString>,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send {
        lock(&self.asked).push(url.to_string());
        let answer = self.answers.iter().find(|(at, _)| at == url);
        let answer = answer.map_or(Err(FetchError::Status(404)), |(_, answer)| answer.clone());
        std::future::ready(answer)
    }
}

fn link(url: &str) -> ManifestSource {
    let url = Url::parse(url).unwrap();
    ManifestSource::Url {
        url,
        from_link: true,
    }
}

fn open(source: &ManifestSource, policies: &Policies, served: &Served) -> Result<Manifest, String> {
    now(load_manifest(source, overseen(policies), served)).map_err(|error| error.to_string())
}

fn desk_bytes() -> Vec<u8> {
    std::fs::read(fixture_path("qordia.json")).unwrap()
}

#[test]
fn policy_that_cannot_be_read_or_does_not_allow_this_runtime_stops_it() {
    let unreadable = PolicyError::Unreadable {
        level: Level::Machine,
        reason: "access denied".to_owned(),
    };
    let read = read_policy(&FakeSource(Err(unreadable.clone())));
    let error = admit_runtime(read, &VERSION, unaudited()).unwrap_err();
    assert_eq!(error, unreadable);
    let read = Read {
        machine: Some(json!({"AllowedRuntimeVersions": ">=0.5", "DevToolsEnabled": "no"})),
        user: None,
    };
    let read = read_policy(&FakeSource(Ok(read)));
    let error = admit_runtime(read, &VERSION, unaudited()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "machine policy, AllowedRuntimeVersions: it allows Qordia >=0.5, and this is 0.4.1\n  \
         fix: install a version it allows, or ask IT to allow this one"
    );
}

#[test]
fn with_require_signed_manifest_only_a_desk_signed_by_a_trusted_key_for_its_place_opens() {
    let it = Signer::new("it-2026", 7).unwrap();
    let policies = machine_policy(json!({
        "RequireSignedManifest": true, "ManifestSigningKeys": [it.public_key()]}));
    let bytes = desk_bytes();
    let refused = |signature: &[u8]| {
        let served = Served::default().page(DESK, &bytes);
        let served = served.page(SIGNATURE, signature);
        open(&link(DESK), &policies, &served).unwrap_err()
    };
    let not_signed = open(
        &link(DESK),
        &policies,
        &Served::default().page(DESK, &bytes),
    );
    assert_eq!(
        not_signed.unwrap_err(),
        "machine policy, RequireSignedManifest: it opens only signed desks, and the desk at \
         https://desks.example/trading/qordia.json: it is not signed\n  fix: sign it with a key \
         in ManifestSigningKeys (`qordia manifest sign`)"
    );
    let place = "https://desks.example/trading/";
    let stranger = Signer::new("it-2026", 9).unwrap();
    let changed = [&bytes[..], b" "].concat();
    for wrong in [stranger.sign(&bytes, place), it.sign(&changed, place)] {
        assert!(refused(&wrong).contains("its signature does not match it"));
    }
    let unknown = Signer::new("someone", 7).unwrap().sign(&bytes, place);
    assert!(refused(&unknown).contains("the key someone, which it does not trust"));
    let elsewhere = it.sign(&bytes, "https://desks.example/sales/");
    assert!(refused(&elsewhere).contains(
        "its signature is for https://desks.example/sales/, not https://desks.example/trading/qordia.json"
    ));

    let served = Served::default().page(DESK, &bytes);
    let served = served.page(SIGNATURE, &it.sign(&bytes, place));
    let desk = open(&link(DESK), &policies, &served).unwrap();
    assert_eq!(desk.platform().name, "Test Desk");
    assert_eq!(served.asked(), [DESK, SIGNATURE]);
}

#[test]
fn a_link_to_a_desk_policy_does_not_allow_is_refused_before_anything_is_fetched() {
    let policies = machine_policy(json!({"AllowedManifestUrls": ["https://desks.example/"]}));
    let elsewhere = "https://elsewhere.example/qordia.json";
    let served = Served::default().page(elsewhere, &desk_bytes());
    assert_eq!(
        open(&link(elsewhere), &policies, &served).unwrap_err(),
        "machine policy, AllowedManifestUrls: it does not allow the desk at \
         https://elsewhere.example/qordia.json, and it trusts no key to sign it\n  fix: ask IT \
         to allow it, or sign it with a key in ManifestSigningKeys (`qordia manifest sign`)"
    );
    assert_eq!(served.asked(), Vec::<String>::new());

    let served = Served::default().page(DESK, &desk_bytes());
    assert!(open(&link(DESK), &policies, &served).is_ok());
    assert_eq!(served.asked(), [DESK]);
}

#[test]
fn a_desk_is_judged_by_where_it_redirects_to() {
    let policies = machine_policy(json!({"AllowedManifestUrls": ["https://desks.example/"]}));
    let elsewhere = "https://elsewhere.example/qordia.json";
    let served = Served::default().redirect(DESK, elsewhere, &desk_bytes());
    let error = open(&link(DESK), &policies, &served).unwrap_err();
    assert!(
        error.contains("the desk at https://elsewhere.example/qordia.json, and it trusts no key")
    );
    assert_eq!(served.asked(), [DESK]);
}

#[test]
fn a_signature_that_cannot_be_fetched_refuses_the_desk() {
    let key = Signer::new("it-2026", 7).unwrap().public_key();
    let policies = machine_policy(json!({"ManifestSigningKeys": [key], "AllowedManifestUrls": []}));
    let answering = |status| {
        let served = Served::default().page(DESK, &desk_bytes());
        let served = served.answer(SIGNATURE, Err(FetchError::Status(status)));
        open(&link(DESK), &policies, &served).unwrap_err()
    };
    assert_eq!(
        answering(500),
        "cannot fetch https://desks.example/trading/qordia.json.jws: the server answered with status 500"
    );
    // As S3 answers for a file that is not there.
    assert!(answering(403).contains("and it is not signed"));
}

/// Writes the test desk at `path`, with its folders.
fn write_desk(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, desk_bytes()).unwrap();
}

#[test]
fn a_local_desk_is_matched_on_its_real_path_and_signed_beside_it() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().canonicalize().unwrap().join("Desks");
    write_desk(&real.join("qordia.json"));
    write_desk(&real.join("other/qordia.json"));
    let allowed = Url::from_directory_path(&real).unwrap();
    let it = Signer::new("it-2026", 7).unwrap();
    let policies = machine_policy(json!({
        "AllowedManifestUrls": [allowed.join("qordia.json").unwrap()],
        "ManifestSigningKeys": [it.public_key()]}));
    let open = |path: &Path| {
        open(
            &ManifestSource::File(path.to_owned()),
            &policies,
            &Served::default(),
        )
    };

    let desk = open(&real.join("qordia.json")).unwrap();
    assert_eq!(desk.location(), &allowed.join("qordia.json").unwrap());
    // As the file system has it, whatever the case it was named in.
    #[cfg(windows)]
    assert_eq!(
        open(&real.join("QORDIA.JSON")).unwrap().location(),
        desk.location()
    );
    let other = real.join("other/qordia.json");
    assert!(open(&other).unwrap_err().ends_with("it is not signed\n  fix: ask IT to allow it, or sign it with a key in ManifestSigningKeys (`qordia manifest sign`)"));
    let place = allowed.join("other/").unwrap();
    std::fs::write(
        real.join("other/qordia.json.jws"),
        it.sign(&desk_bytes(), place.as_str()),
    )
    .unwrap();
    assert_eq!(
        open(&other).unwrap().location().as_str(),
        format!("{place}qordia.json")
    );
}

/// Makes a link at `link` to the file `target`: false where this user may not make links, as on
/// Windows without developer mode.
fn symlink(target: &Path, link: &Path) -> bool {
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    match made {
        Ok(()) => true,
        Err(error) if cfg!(windows) && error.raw_os_error() == Some(PRIVILEGE_NOT_HELD) => false,
        Err(error) => panic!("cannot make a link: {error}"),
    }
}

#[test]
fn a_link_to_a_desk_opens_it_where_it_really_is() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().canonicalize().unwrap();
    write_desk(&real.join("desks/qordia.json"));
    // Beside the link, bundles the desk must not load.
    std::fs::create_dir_all(real.join("mine/blotter")).unwrap();
    if !symlink(
        &real.join("desks/qordia.json"),
        &real.join("mine/qordia.json"),
    ) {
        eprintln!("skipped: this user may not make links");
        return;
    }
    let allowed = Url::from_directory_path(real.join("desks")).unwrap();
    let policies = machine_policy(json!({"AllowedManifestUrls": [allowed]}));
    let source = ManifestSource::File(real.join("mine/qordia.json"));
    let desk = open(&source, &policies, &Served::default()).unwrap();
    assert_eq!(desk.location(), &allowed.join("qordia.json").unwrap());
}

#[test]
fn policy_limits_how_long_a_desk_works_offline() {
    let mut desk: Value = serde_json::from_slice(&desk_bytes()).unwrap();
    desk["auth"] = sign_in_settings();
    let served = Served::default().page(DESK, desk.to_string().as_bytes());
    let offline = |policies: &Policies| {
        let manifest = open(&link(DESK), policies, &served).unwrap();
        manifest.auth().unwrap().offline
    };
    assert_eq!(offline(&machine_policy(json!({}))), None);
    let policies = machine_policy(json!({"OfflineGraceMinutes": 480}));
    assert_eq!(offline(&policies), Some(Duration::from_mins(480)));
}

#[test]
fn policy_narrows_where_a_desk_keeps_its_state() {
    let mut desk: Value = serde_json::from_slice(&desk_bytes()).unwrap();
    desk["state"] = json!({"local": {"mode": "cache"},
        "remote": {"url": "https://state.acme.example", "scopes": ["documents"]}});
    desk["auth"] = sign_in_settings();
    let served = || Served::default().page(DESK, desk.to_string().as_bytes());
    let policies = machine_policy(json!({"StateLocalMode": "memory",
        "AllowedStateServices": ["https://state.acme.example/"]}));
    let manifest = open(&link(DESK), &policies, &served()).unwrap();
    assert_eq!(manifest.state().local, LocalMode::Memory);

    let elsewhere =
        machine_policy(json!({"AllowedStateServices": ["https://state.other.example/"]}));
    assert_eq!(
        open(&link(DESK), &elsewhere, &served()).unwrap_err(),
        "machine policy, AllowedStateServices: it does not allow the state service at \
         https://state.acme.example/\n  fix: ask IT to allow it"
    );
}

#[test]
fn with_require_module_integrity_only_the_runtimes_own_modules_run() {
    let root = tempfile::tempdir().unwrap();
    let write = |at: &str, id: &str| write_module(root.path(), at, id, "*");
    write("desk/modules/audit", "acme.audit");
    // The runtime's own comes first, as one installed beside the desk may not run.
    write("node_modules/@acme/dock", "acme.dock");
    write("runtime/@acme/dock", "acme.own-dock");
    write("node_modules/@acme/clock", "acme.clock");
    let modules = json!([{"source": "./modules/audit"}, {"source": "@acme/dock"},
        {"source": "@acme/clock"}]);
    let policies = machine_policy(json!({"RequireModuleIntegrity": true}));

    let (registry, left_out) = load_desk(root.path(), &modules, &no_fetch(), false, &policies);
    assert_eq!(ids(&registry), ["acme.own-dock"]);
    assert_eq!(left_out.len(), 2, "{left_out:?}");
    let refused = " may not run: machine policy, RequireModuleIntegrity: it runs only modules pinned by an integrity hash";
    assert!(left_out[0].ends_with(&format!("/desk/modules/audit/{refused}\n  fix: give the module's .tgz and its integrity in the desk's manifest")), "{left_out:?}");
    assert!(
        left_out[1].contains(&format!("/node_modules/@acme/clock/{refused}")),
        "{left_out:?}"
    );
}

#[test]
fn policy_names_the_modules_a_desk_may_run_and_where_they_come_from() {
    let root = tempfile::tempdir().unwrap();
    write_module(root.path(), "desk/modules/audit", "acme.audit", "*");
    write_module(root.path(), "desk/modules/blotter", "acme.blotter", "*");
    let modules = json!([{"source": "./modules/audit"}, {"source": "./modules/blotter"},
        {"source": "https://modules.other.example/tools/", "permissions": []}]);
    let policies = machine_policy(json!({"AllowedModules": ["acme.audit", "qordia.*"],
        "AllowedModuleRegistries": ["https://modules.acme.example/"]}));

    let (registry, left_out) = load_desk(root.path(), &modules, &no_fetch(), false, &policies);
    assert_eq!(ids(&registry), ["acme.audit"]);
    assert!(left_out[0].contains("/desk/modules/blotter/ may not run: machine policy, AllowedModules: it does not allow the module acme.blotter"), "{left_out:?}");
    // Refused before it is fetched: fetching it would fail.
    assert_eq!(
        left_out[1],
        "the module at https://modules.other.example/tools/ may not run: machine policy, \
         AllowedModuleRegistries: it does not allow modules from \
         https://modules.other.example/tools/\n  fix: ask IT to allow it"
    );
    assert_eq!(left_out.len(), 2);
}

#[test]
fn a_module_is_judged_by_where_it_redirects_to() {
    let root = tempfile::tempdir().unwrap();
    let modules = json!([{"source": "https://modules.acme.example/tools/", "permissions": []}]);
    let tools = json!({"id": "acme.tools", "version": "1.0.0", "engine": "*", "title": "Tools",
        "main": "index.js"});
    let redirected = CannedFetch(Ok(Fetched {
        url: Url::parse("https://elsewhere.example/tools/qordia-module.json").unwrap(),
        body: tools.to_string().into_bytes(),
    }));
    let policies =
        machine_policy(json!({"AllowedModuleRegistries": ["https://modules.acme.example/"]}));
    let (registry, left_out) = load_desk(root.path(), &modules, &redirected, false, &policies);
    assert_eq!(ids(&registry), Vec::<String>::new());
    assert_eq!(
        left_out,
        [
            "the module at https://elsewhere.example/tools/ may not run: machine policy, \
          AllowedModuleRegistries: it does not allow modules from \
          https://elsewhere.example/tools/\n  fix: ask IT to allow it"
        ]
    );
}
