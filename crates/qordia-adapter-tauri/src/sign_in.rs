//! The sign-in page: the runtime's own page, where the user signs in to the desk, or out.

use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

use crate::desk;
use crate::environment::build_window;

/// The sign-in page's window label.
pub const SIGN_IN: &str = "sign-in";

/// Brings the sign-in page to the front, or opens it, titled with the desk's name. Safe in event
/// handlers: a new window is built on a worker, because building one inside a handler deadlocks
/// on Windows.
pub(crate) fn raise<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(SIGN_IN) {
        let shown = window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus());
        if let Err(error) = shown {
            tracing::warn!(%error, "cannot show the sign-in page");
        }
        return;
    }
    let title = desk(app).map_or_else(String::new, |desk| desk.manifest().platform().name.clone());
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let builder =
            WebviewWindowBuilder::new(&app, SIGN_IN, WebviewUrl::App("index.html".into()))
                .title(title)
                .inner_size(420.0, 520.0);
        if let Err(error) = build_window(builder, &app) {
            tracing::warn!(%error, "cannot open the sign-in page");
        }
    });
}
