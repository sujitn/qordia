//! The built-in launcher: the shell's own page, which lists the desk's apps, or lets the user sign
//! in to it. It becomes a module in M6.

use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

use crate::desk;

/// The launcher window's label.
pub const LAUNCHER: &str = "launcher";

/// Shows the launcher, opening it if needed, titled with the desk's
/// name. Safe in event handlers: a new window is built on a worker, because building one inside a
/// handler deadlocks on Windows.
pub fn show_launcher<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(LAUNCHER) {
        let shown = window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus());
        if let Err(error) = shown {
            tracing::warn!(%error, "cannot show the launcher");
        }
        return;
    }
    let title = desk(app).map_or_else(String::new, |desk| desk.manifest().platform().name.clone());
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let built = WebviewWindowBuilder::new(&app, LAUNCHER, WebviewUrl::App("index.html".into()))
            .title(title)
            .inner_size(420.0, 520.0)
            .build();
        if let Err(error) = built {
            tracing::warn!(%error, "cannot open the launcher");
        }
    });
}
