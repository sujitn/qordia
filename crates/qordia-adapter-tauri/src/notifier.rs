//! The operating system's notifications.
//!
//! These go straight to the system, not through Tauri's notification plugin, which would replace
//! `window.Notification` in every app's page.

use qordia_runtime::SystemNotifier;

/// Shows notifications as the operating system's, each on a thread of Tauri's blocking pool.
#[derive(Debug)]
pub struct OsNotifier {
    /// The app id Windows shows them from, or `None` for its default: a build run from Cargo's
    /// target folder has no installer to register its own.
    #[cfg(windows)]
    app_id: Option<String>,
}

impl OsNotifier {
    /// A notifier for the app `identifier`, as in its Tauri config.
    #[must_use]
    pub fn new(identifier: &str) -> Self {
        #[cfg(target_os = "macos")]
        {
            let app = if built_by_cargo() {
                "com.apple.Terminal"
            } else {
                identifier
            };
            if let Err(error) = notify_rust::set_application(app) {
                tracing::warn!(app, %error, "notifications may not show as the app's");
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = identifier;
        Self {
            #[cfg(windows)]
            app_id: (!built_by_cargo()).then(|| identifier.to_owned()),
        }
    }
}

impl SystemNotifier for OsNotifier {
    fn notify(&self, title: &str, body: &str) {
        let mut notification = notify_rust::Notification::new();
        notification.summary(title).body(body);
        #[cfg(windows)]
        if let Some(app_id) = &self.app_id {
            notification.app_id(app_id);
        }
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(error) = notification.show() {
                tracing::warn!(%error, "the system did not show a notification");
            }
        });
    }
}

/// Whether this executable runs from Cargo's `target/debug` or `target/release` folder.
#[cfg(any(windows, target_os = "macos"))]
fn built_by_cargo() -> bool {
    use std::ffi::OsStr;
    use std::path::Path;

    let exe = std::env::current_exe().unwrap_or_default();
    let mut folders = exe.ancestors().skip(1).map(Path::file_name);
    let (profile, target) = (folders.next().flatten(), folders.next().flatten());
    let profile = profile.and_then(OsStr::to_str);
    target == Some(OsStr::new("target")) && matches!(profile, Some("debug" | "release"))
}
