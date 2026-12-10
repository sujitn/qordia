//! Crash dumps, posted as Crashpad posts them, and what becomes of each as the place answers.
#![cfg(test)]

mod support;

use std::fs::{self, File};
use std::path::Path;
use std::sync::{Arc, Mutex};

use qordia_adapter_http::{Network, crash_reporter};
use qordia_audit::{Crashed, Minidump};
use qordia_auth::SecretStore;
use qordia_auth::fakes::MemorySecrets;
use qordia_core::Limit;

use crate::support::http_server;

fn dump(folder: &Path, of: Crashed, name: &str) -> Minidump {
    let file = folder.join(format!("{}-{name}.dmp", of.name()));
    fs::write(&file, format!("MDMP {name}")).unwrap();
    Minidump { file, of }
}

#[test]
fn each_dump_goes_in_its_own_form_until_the_place_cannot_take_one_now() {
    let tasks = tokio::runtime::Runtime::new().unwrap();
    let (base, got) = tasks.block_on(http_server("/minidump", &[200, 413, 500]));
    let url = base.join("minidump?key=public").unwrap();
    let folder = tempfile::tempdir().unwrap();
    let large = dump(folder.path(), Crashed::Webview, "large");
    let past = u64::try_from(Limit::CrashDumpBytes.max()).unwrap() + 1;
    File::options()
        .write(true)
        .open(&large.file)
        .unwrap()
        .set_len(past)
        .unwrap();
    let dumps = [
        dump(folder.path(), Crashed::Runtime, "a"),
        large,
        dump(folder.path(), Crashed::Webview, "b"),
        dump(folder.path(), Crashed::Runtime, "c"),
        dump(folder.path(), Crashed::Runtime, "d"),
    ];
    let secrets = Arc::new(MemorySecrets::default());
    let entry = format!("endpoint:{}", url.origin().ascii_serialization());
    secrets.save(&entry, &"abc".into()).unwrap();
    let secrets: Arc<dyn SecretStore> = secrets;
    let network = Network::new(&[], &[]).unwrap();
    let reporter = crash_reporter(url, "0.4.0".to_owned(), &network, Some(&secrets)).unwrap();
    let done = Mutex::new(Vec::new());
    let heard = |dump: &Minidump| done.lock().unwrap().push(dump.file.clone());
    reporter.send(&dumps, tasks.handle(), heard);

    let done = done.into_inner().unwrap();
    let files = |dumps: &[Minidump]| dumps.iter().map(|it| it.file.clone()).collect::<Vec<_>>();
    assert_eq!(
        done,
        files(&dumps[..3]),
        "taken, too large, refused for good"
    );
    let forms = got.bodies.lock().unwrap().clone();
    assert_eq!(
        forms.len(),
        3,
        "a, b and c: d waits for the next start, as c does"
    );
    assert_eq!(*got.tokens.lock().unwrap(), ["Bearer abc"; 3]);
    let form = String::from_utf8_lossy(&forms[1]);
    for part in [
        "name=\"prod\"\r\n\r\nQordia\r\n",
        "name=\"ver\"\r\n\r\n0.4.0\r\n",
        "name=\"ptype\"\r\n\r\nwebview\r\n",
        "name=\"upload_file_minidump\"; filename=\"webview-b.dmp\"\r\n",
        "Content-Type: application/octet-stream\r\n\r\nMDMP b\r\n",
    ] {
        assert!(form.contains(part), "{part:?} is not in {form}");
    }
}
