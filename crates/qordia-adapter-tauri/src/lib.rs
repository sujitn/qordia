//! The Tauri adapter: opens app windows (`WindowHost`), carries the desktop agent's messages and
//! window events to their pages (`Transport` and `EventSink`), puts each app's IPC access in force as a Tauri capability,
//! serves static app bundles, carries the `qordia` IPC plugin, and provides the desktop around
//! a desk (tray, icon, link prompt).
//!
//! Adapter crate: it translates decisions made in the domain crates and holds no business
//! rules. Generic over the Tauri runtime, so tests drive the same code on the mock runtime.
#![forbid(unsafe_code)]

mod bundle;
mod calls;
mod capability;
mod desk;
mod host;
mod launcher;
mod pages;
mod plugin;
mod reports;
mod resolver;
mod system;

use std::path::PathBuf;
use std::sync::Arc;

use qordia_core::{AppId, AppKey, InstanceId};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

pub use bundle::serve_bundles;
pub use capability::grant;
pub use desk::{confirm_link, icon, keep_running_in_tray, report_failure, tray};
pub use host::TauriWindowHost;
pub use launcher::{LAUNCHER, show_launcher};
pub use pages::{Pages, manage_pages};
pub use plugin::plugin;
pub use system::{OsPresence, OsRandom, SystemClock};

/// The window label of an app instance: `app:<key>:<instance>`. Keys never contain `:`,
/// so the label names exactly one app.
#[must_use]
pub fn window_label(key: &AppKey, instance: &InstanceId) -> String {
    format!("app:{key}:{instance}")
}

/// The label pattern of every window of the app with `key`, for its capability.
fn window_pattern(key: &AppKey) -> String {
    format!("app:{key}:*")
}

/// The instance an app window's label names, or `None` for any other window.
fn instance_of(label: &str) -> Option<InstanceId> {
    let (_key, instance) = label.strip_prefix("app:")?.split_once(':')?;
    InstanceId::parse(instance).ok()
}

/// The window of an app instance.
fn window_of<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId) -> Option<WebviewWindow<R>> {
    let desk = desk(app)?;
    let key = &desk.app_of(instance).ok()?.key;
    app.get_webview_window(&window_label(key, instance))
}

/// The runtime the app manages, once start-up has put it there.
fn desk<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<qordia_runtime::Runtime>> {
    app.try_state::<Arc<qordia_runtime::Runtime>>()
        .map(|state| Arc::clone(&state))
}

/// The URI scheme that serves the bundle of the app with `key`.
fn bundle_scheme(key: &AppKey) -> String {
    format!("app-{key}")
}

/// Why the adapter could not set an app up.
#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    /// An app's bundle folder is missing or unreadable.
    #[error("the bundle folder of app `{app}` ({}) cannot be used: {source}", path.display())]
    BundleFolder {
        /// The app.
        app: AppId,
        /// The folder.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
    /// Tauri refused a capability.
    #[error("cannot grant IPC access to app key `{key}`: {reason}")]
    Grant {
        /// The app's key.
        key: String,
        /// Tauri's reason.
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_core::fakes::SequentialIdGen;

    #[test]
    fn labels_name_one_instance_of_one_app() {
        let key = AppKey::of(&AppId::parse("chart").unwrap()).unwrap();
        let instance = InstanceId::generate(&SequentialIdGen::new());
        let label = window_label(&key, &instance);
        assert_eq!(label, "app:chart:00000000-0000-0000-0000-000000000001");
        assert_eq!(instance_of(&label), Some(instance));
        assert_eq!(window_pattern(&key), "app:chart:*");
        assert_eq!(bundle_scheme(&key), "app-chart");
        for other in [LAUNCHER, "app:chart", "app:chart:", "main"] {
            assert_eq!(instance_of(other), None, "{other}");
        }
    }
}
