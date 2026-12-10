//! Diagnostics: one zip of what shows why a desk misbehaves, without what may be secret.

use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use qordia_audit::{Heartbeat, shown, shown_manifest};
use qordia_core::{Limit, redact};
use qordia_runtime::read_file;
use serde_json::{Value, json};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::crashes::Crashes;
use crate::file::AUDIT;
use crate::log::LOG;
use crate::rotating::{Kind, newest};

/// What diagnostics hold beside what the runtime's folders keep.
pub struct Diagnostics<'a> {
    /// The versions of the runtime, of its webview and of the operating system.
    pub versions: &'a Heartbeat,
    /// The policy of the computer and of its user, as it is kept, or why it cannot be read.
    pub policy: Result<Value, String>,
    /// The bytes of the desk's manifest, as it was loaded, or why there are none.
    pub manifest: Result<&'a [u8], String>,
    /// The runtime's logs folder.
    pub logs: Option<&'a Path>,
    /// The runtime's audit folder.
    pub audit: Option<&'a Path>,
    /// The runtime's crash dumps.
    pub crashes: Option<&'a Crashes>,
    /// Where WebView2 keeps the dumps of the desk's webviews until the desk next starts.
    pub webview_crashes: Option<&'a Path>,
}

/// Writes `diagnostics` to the zip `to`, first beside it, then in its place:
/// - `versions.json`, `policy.json` and `manifest.json`, as [`shown`] and [`shown_manifest`] show
///   them;
/// - `logs/`, the newest log files, each through [`redact`];
/// - `audit/`, the newest audit files as they are, which `qordia audit verify` still checks;
/// - `crashes.txt`, a line for each crash dump, also those WebView2 still keeps, never a dump;
/// - `problems.txt`, what could not be collected, if anything.
///
/// Of logs and of audit files, it takes [`Limit::DiagnosticsBytes`] each at most.
///
/// # Errors
///
/// When the zip cannot be written.
pub fn write_diagnostics(to: &Path, diagnostics: Diagnostics<'_>) -> io::Result<()> {
    let mut name = OsString::from(to.as_os_str());
    name.push(".part");
    let part = Path::new(&name);
    let written = write_zip(File::create(part)?, diagnostics).and_then(|()| fs::rename(part, to));
    if written.is_err() {
        fs::remove_file(part).ok();
    }
    written
}

fn write_zip(file: File, diagnostics: Diagnostics<'_>) -> io::Result<()> {
    let mut zip = Zip {
        writer: ZipWriter::new(file),
        problems: Vec::new(),
    };
    let Heartbeat {
        version,
        webview,
        os,
    } = diagnostics.versions;
    let versions = json!({
        "runtime": version,
        "webview": webview,
        "os": os,
        "arch": std::env::consts::ARCH,
    });
    zip.add_text("versions.json", shown(versions))?;
    let policy = diagnostics
        .policy
        .and_then(|policy| shown(policy).map_err(|e| e.to_string()));
    zip.add_text("policy.json", policy)?;
    zip.add_text(
        "manifest.json",
        diagnostics.manifest.and_then(shown_manifest),
    )?;
    zip.add_folder("logs", diagnostics.logs, &LOG, |log| {
        redact(&String::from_utf8_lossy(&log)).into_bytes()
    })?;
    zip.add_folder("audit", diagnostics.audit, &AUDIT, |sealed| sealed)?;
    let reports = diagnostics.webview_crashes;
    let crashes = diagnostics
        .crashes
        .map(|crashes| crashes.listed(reports).join("\n"));
    let crashes = crashes.ok_or("its folder is not known");
    zip.add_text("crashes.txt", crashes.map(|text| redact(&text)))?;
    if !zip.problems.is_empty() {
        let problems = redact(&zip.problems.join("\n"));
        zip.add("problems.txt", problems.as_bytes())?;
    }
    zip.writer.finish()?;
    Ok(())
}

/// A zip being written, and what could not go in it.
struct Zip {
    writer: ZipWriter<File>,
    problems: Vec<String>,
}

impl Zip {
    /// Adds `bytes` as the file `name`.
    fn add(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.writer.start_file(name, SimpleFileOptions::default())?;
        self.writer.write_all(bytes)
    }

    /// Adds the text `text` as the file `name`, or why there is none to the problems.
    fn add_text(&mut self, name: &str, text: Result<String, impl Display>) -> io::Result<()> {
        match text {
            Ok(text) => self.add(name, text.as_bytes()),
            Err(why) => {
                self.problems.push(format!("{name}: {why}"));
                Ok(())
            }
        }
    }

    /// Adds the newest files of `kind` in `folder` to the folder `name`, each as `shown` shows
    /// it.
    fn add_folder(
        &mut self,
        name: &str,
        folder: Option<&Path>,
        kind: &Kind,
        shown: fn(Vec<u8>) -> Vec<u8>,
    ) -> io::Result<()> {
        let Some(folder) = folder else {
            self.problems
                .push(format!("{name}: its folder is not known"));
            return Ok(());
        };
        let files = match newest(folder, kind, Limit::DiagnosticsBytes) {
            Ok(files) => files,
            Err(error) => {
                self.problems.push(format!("{name}: {error}"));
                return Ok(());
            }
        };
        for file in files {
            let file_name = file.file_name().unwrap_or_default().to_string_lossy();
            let path = format!("{name}/{file_name}");
            match read_file(&file, kind.file.max()) {
                Ok(bytes) => self.add(&path, &shown(bytes))?,
                Err(error) => self.problems.push(format!("{path}: {error}")),
            }
        }
        Ok(())
    }
}
