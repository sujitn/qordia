//! The diagnostics zip: what it holds, and what it never does.
#![cfg(test)]

use std::fs;
use std::io::Read;
use std::path::Path;

use qordia_adapter_audit::{Crashes, Diagnostics, write_diagnostics};
use qordia_audit::Heartbeat;
use serde_json::{Value, json};
use zip::ZipArchive;

/// A word too long to be anything but a secret, as M4's redaction sees it.
const LONG: &str = "LOGSECRETxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

/// The folders of a runtime: a log line with a long word, an audit file, and a crash dump.
fn folders(root: &Path) -> Crashes {
    for folder in ["logs", "audit", "crashes"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    let log = format!("INFO qordia: started token={LONG}\nINFO qordia: ok\n");
    fs::write(root.join("logs/20261210T000000000Z-1-0.log"), log).unwrap();
    let sealed = format!(
        "{{\"hash\":\"{}\",\"prev\":\"{}\",\"seq\":0}}\n",
        "a".repeat(64),
        "0".repeat(64)
    );
    fs::write(root.join("audit/20261210T000000000Z-1-0.ndjson"), sealed).unwrap();
    fs::write(root.join("crashes/runtime-0123.dmp"), "DUMPBYTES").unwrap();
    Crashes::new(root.join("crashes"))
}

/// The files of the zip at `path`, by name.
fn unzipped(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut zip = ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut files = Vec::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        files.push((file.name().unwrap().into_owned(), bytes));
    }
    files
}

fn text<'a>(files: &'a [(String, Vec<u8>)], name: &str) -> &'a str {
    let file = files.iter().find(|(named, _)| named == name);
    std::str::from_utf8(&file.unwrap_or_else(|| panic!("no {name}")).1).unwrap()
}

/// The markers of what the zip must not hold: secrets, and a dump's bytes.
const SECRETS: [&str; 6] = [
    "LOGSECRET",
    "TOKENSECRET",
    "URLSECRET",
    "SETTINGSECRET",
    "POLICYSECRET",
    "DUMPBYTES",
];

/// A manifest with a secret under a token's name, in a URL's query and in a module's settings.
fn manifest() -> String {
    let app = json!({ "appId": "a", "hostManifests": { "x": { "accessToken": "TOKENSECRET" } } });
    let state = json!({ "remote": { "url": "https://state.acme.example/v1?key=URLSECRET" } });
    let module = json!({ "package": "@acme/feed", "settings": { "apiKey": "SETTINGSECRET" } });
    let platform = json!({ "id": "acme", "name": "Acme" });
    let manifest =
        json!({ "platform": platform, "apps": [app], "state": state, "modules": [module] });
    manifest.to_string()
}

/// The versions diagnostics name.
fn versions() -> Heartbeat {
    Heartbeat {
        version: "0.4.1".to_owned(),
        webview: Some("143.0.3650.80".to_owned()),
        os: None,
    }
}

/// Diagnostics with none of what the runtime keeps.
fn nothing(versions: &Heartbeat) -> Diagnostics<'_> {
    Diagnostics {
        versions,
        policy: Err("not read".to_owned()),
        manifest: Err("not read".to_owned()),
        logs: None,
        audit: None,
        crashes: None,
        webview_crashes: None,
    }
}

#[test]
fn a_zip_holds_what_shows_a_problem_and_no_secret() {
    let root = tempfile::tempdir().unwrap();
    let crashes = folders(root.path());
    let reports = root.path().join("reports");
    fs::create_dir(&reports).unwrap();
    fs::write(reports.join("0456.dmp"), "DUMPBYTES").unwrap();
    let (manifest, to) = (manifest(), root.path().join("diagnostics.zip"));
    let crash_reports = json!({ "CrashReportUrl": "https://crash.acme.example/?k=POLICYSECRET" });
    let versions = versions();
    let diagnostics = Diagnostics {
        versions: &versions,
        policy: Ok(json!({ "machine": crash_reports, "user": null })),
        manifest: Ok(manifest.as_bytes()),
        logs: Some(&root.path().join("logs")),
        audit: Some(&root.path().join("audit")),
        crashes: Some(&crashes),
        webview_crashes: Some(&reports),
    };
    write_diagnostics(&to, diagnostics).unwrap();
    let files = unzipped(&to);
    let mut names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    let audit = "audit/20261210T000000000Z-1-0.ndjson";
    let log = "logs/20261210T000000000Z-1-0.log";
    let rest = ["manifest.json", "policy.json", "versions.json"];
    assert_eq!(names, [&[audit, "crashes.txt", log][..], &rest].concat());
    let sealed = fs::read_to_string(root.path().join(audit)).unwrap();
    assert_eq!(
        text(&files, audit),
        sealed,
        "as it is, so that it still verifies"
    );
    let everything: String = files
        .iter()
        .map(|(_, bytes)| String::from_utf8_lossy(bytes))
        .collect();
    for secret in SECRETS {
        assert!(!everything.contains(secret), "{secret} is in the zip");
    }
    assert!(text(&files, log).ends_with("INFO qordia: ok\n"));
    let manifest: Value = serde_json::from_str(text(&files, "manifest.json")).unwrap();
    assert_eq!(
        manifest["state"]["remote"]["url"],
        "https://state.acme.example/v1"
    );
    let dumps: Vec<&str> = text(&files, "crashes.txt").lines().collect();
    assert_eq!(
        dumps.len(),
        2,
        "the runtime's dump, and the one WebView2 keeps"
    );
    assert!(dumps.iter().all(|line| line.ends_with("not sent")));
    assert!(text(&files, "versions.json").contains(r#""runtime": "0.4.1""#));
    assert!(!root.path().join("diagnostics.zip.part").exists());
}

#[test]
fn what_cannot_be_collected_is_left_out_and_said_why() {
    let root = tempfile::tempdir().unwrap();
    let to = root.path().join("diagnostics.zip");
    let versions = versions();
    let diagnostics = Diagnostics {
        policy: Err("the registry: access denied".to_owned()),
        manifest: Ok(b"{\"modules\": [{\"settings\": {\"k\": \"SETTINGSECRET\"}}"),
        audit: Some(&root.path().join("missing")),
        ..nothing(&versions)
    };
    write_diagnostics(&to, diagnostics).unwrap();
    let files = unzipped(&to);
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["versions.json", "problems.txt"]);
    let problems: Vec<&str> = text(&files, "problems.txt").lines().collect();
    assert_eq!(problems[0], "policy.json: the registry: access denied");
    assert!(
        problems[1].starts_with("manifest.json: at modules: EOF while parsing"),
        "{problems:?}"
    );
    let not_known = [
        "logs: its folder is not known",
        "crashes.txt: its folder is not known",
    ];
    assert!(problems.ends_with(&not_known), "{problems:?}");
    assert!(!problems.concat().contains("SETTINGSECRET"));
}

#[test]
fn a_zip_that_cannot_be_written_leaves_nothing() {
    let root = tempfile::tempdir().unwrap();
    let to = root.path().join("no folder/diagnostics.zip");
    let versions = versions();
    assert!(write_diagnostics(&to, nothing(&versions)).is_err());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}
