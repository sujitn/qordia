//! Diagnostics: one zip of the runtime's versions, policy, the desk's manifest, its latest logs and
//! audit files, and the list of its crash dumps, for `--diagnostics <file>` or the tray.

use std::io;
use std::path::Path;
use std::process::ExitCode;

use qordia_adapter_audit::{Diagnostics, write_diagnostics};
use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch};
use qordia_adapter_tauri::{SystemClock, tell};
use qordia_core::Clock;
use qordia_policy::PolicySource;
use qordia_runtime::{diagnostics_file, manifest_bytes, read_policy};
use serde_json::json;

use crate::folders::Kept;
use crate::{audit, find_manifest, network, stored_policy};

/// Writes diagnostics of what the runtime `kept`, if `args` ask for them with `--diagnostics
/// <file>`, instead of opening a desk. It says where they are, or what went wrong, on stderr, and
/// in a dialog only when there is no stderr, so that a script that reads stderr is not held up.
pub(crate) fn when_asked(kept: &Kept, args: &[String]) -> Option<ExitCode> {
    let told = match diagnostics_file(args) {
        Ok(to) => {
            let to = to?;
            let manifest = flag_manifest(args);
            let manifest = manifest.as_deref().map_err(String::clone);
            told(write(kept, manifest, None, &to), &to)
        }
        Err(error) => Err(error.to_string()),
    };
    let (Ok(message) | Err(message)) = &told;
    eprintln!("qordia: {message}");
    if no_stderr() {
        tell(&told);
    }
    Some(if told.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Writes the diagnostics of the desk whose manifest was loaded from `manifest`, with the dumps of
/// its webviews that WebView2 keeps in `reports`, into the user's Downloads folder, and tells the
/// user where.
pub(crate) fn to_downloads(kept: &Kept, reports: Option<&Path>, manifest: &[u8]) {
    let Some(downloads) = dirs::download_dir() else {
        tell(&Err(
            "cannot find the Downloads folder to put diagnostics in".to_owned(),
        ));
        return;
    };
    let name = format!("qordia-diagnostics-{}.zip", SystemClock.now().to_compact());
    let to = downloads.join(name);
    tell(&told(write(kept, Ok(manifest), reports, &to), &to));
}

/// What to tell the user of diagnostics `written` to `to`, or not.
fn told(written: io::Result<()>, to: &Path) -> Result<String, String> {
    let to = to.display();
    match written {
        Ok(()) => Ok(format!(
            "Diagnostics are in {to}. They name you and this computer, and hold no token, context \
             or document."
        )),
        Err(error) => Err(format!("cannot write diagnostics to {to}: {error}")),
    }
}

/// Writes the diagnostics of what the runtime `kept` to `to`, with `manifest`, or why there is
/// none, and the dumps that WebView2 keeps in `reports`.
fn write(
    kept: &Kept,
    manifest: Result<&[u8], String>,
    reports: Option<&Path>,
    to: &Path,
) -> io::Result<()> {
    let policy = stored_policy().read();
    let policy = policy.map(|read| json!({ "machine": read.machine, "user": read.user }));
    let (logs, audit, crashes) = (kept.logs(), kept.audit(), kept.crashes());
    let diagnostics = Diagnostics {
        versions: &audit::heartbeat(&kept.version),
        policy: policy.map_err(|error| error.to_string()),
        manifest,
        logs: logs.as_deref(),
        audit: audit.as_deref(),
        crashes: crashes.as_ref(),
        webview_crashes: reports,
    };
    write_diagnostics(to, diagnostics)
}

/// The bytes of the manifest `args` name, read as a desk reads them from where policy lets one
/// open, or why there are none.
fn flag_manifest(args: &[String]) -> Result<Vec<u8>, String> {
    let policies = read_policy(&stored_policy());
    let policies =
        policies.map_err(|error| format!("not read, as policy is not valid: {error}"))?;
    let source = find_manifest(args)?;
    let network = network(&policies)?;
    let fetch = HttpFetch::new(&network, FETCH_TIMEOUT).map_err(|e| e.to_string())?;
    let read = tauri::async_runtime::block_on(manifest_bytes(&source, &policies, &fetch));
    read.map_err(|error| error.to_string())
}

/// Whether the runtime has no stderr, as a release build on Windows, which is no console program,
/// has none when started from Explorer, `start` or `Start-Process` without a redirect.
fn no_stderr() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        std::io::stderr().as_raw_handle().is_null()
    }
    #[cfg(not(windows))]
    {
        false
    }
}
