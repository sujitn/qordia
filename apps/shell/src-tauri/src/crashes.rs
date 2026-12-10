//! What crashes leave: a process that watches the runtime, and the dumps the runtime and the
//! desk's webviews left, sent where machine policy says (`CrashReportUrl`).

use std::path::PathBuf;
use std::sync::Arc;

use qordia_adapter_audit::{Crashes, sent};
use qordia_adapter_http::{Network, crash_reporter};
use qordia_adapter_keyring::OsKeyring;
use tauri::AppHandle;
use url::Url;

/// Gathers in `crashes` the dumps `app`'s webviews left in `reports`, and sends those of the
/// runtime and the webviews not yet sent to `url`, if policy names one, over `network`, with the
/// token `secrets` keep for it, on a thread of its own.
pub(crate) fn send(
    app: &AppHandle,
    crashes: Crashes,
    reports: Option<PathBuf>,
    url: Option<Url>,
    network: &Network,
    secrets: &Arc<OsKeyring>,
) {
    let version = app.package_info().version.to_string();
    let secrets = super::audit::store(Some(secrets));
    let reporter = url.and_then(|url| crash_reporter(url, version, network, secrets.as_ref()));
    let tasks = tauri::async_runtime::handle().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dumps = crashes.gather(reports.as_deref());
        if let Some(reporter) = reporter {
            reporter.send(&dumps, &tasks, sent);
        }
    });
}
