//! Where every window of the desk is built. On Windows, its webview is made in a WebView2
//! environment the adapter makes, not wry, so that WebView2 keeps its crash dumps here, for the
//! runtime, rather than sending them to Microsoft. Clippy refuses `WebviewWindowBuilder::build`
//! anywhere else.

use std::path::PathBuf;

use tauri::{AppHandle, Manager, Runtime, WebviewWindow, WebviewWindowBuilder};
#[cfg(windows)]
use {qordia_sys_windows::WebViewEnvironment, std::sync::mpsc::sync_channel};

/// Builds the window `builder` describes, in an environment of its own. As wry would, it makes a
/// new one for each window, on the main thread, which it waits for: it shares the browser process
/// of the others while that runs, and otherwise starts one.
#[cfg(windows)]
pub(crate) fn build_window<R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'_, R, M>,
    app: &AppHandle<R>,
) -> Result<WebviewWindow<R>, String> {
    let folder = webview_data(app).map_err(|e| e.to_string())?;
    let (made, done) = sync_channel(1);
    app.run_on_main_thread(move || {
        // The receiver waits below, unless the desk is closing, when nobody needs it.
        made.send(WebViewEnvironment::new(&folder)).ok();
    })
    .map_err(|e| e.to_string())?;
    let environment = done.recv().map_err(|_| "the desk is closing".to_owned())?;
    let environment = environment.map_err(|error| {
        format!("WebView2, which shows the desk's apps, did not start ({error}). Is it installed?")
    })?;
    #[expect(clippy::disallowed_methods, reason = "the one place windows are built")]
    let built = builder.with_environment(environment.com()).build();
    // Released on the main thread, where it was made: had Tauri refused the window, it dropped its
    // reference here, which was not the last. If the desk is closing, it stays alive.
    app.run_on_main_thread(move || drop(environment)).ok();
    built.map_err(|e| e.to_string())
}

/// Builds the window `builder` describes.
#[cfg(not(windows))]
pub(crate) fn build_window<R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'_, R, M>,
    _: &AppHandle<R>,
) -> Result<WebviewWindow<R>, String> {
    #[expect(clippy::disallowed_methods, reason = "the one place windows are built")]
    let built = builder.build();
    built.map_err(|e| e.to_string())
}

/// Where WebView2 keeps the crash dumps of the desk's webviews: under the folder of their data, as
/// its documentation says. `None` where the webview is not WebView2, or the folder is unknown.
#[must_use]
pub fn webview_crash_reports<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let folder = webview_data(app).ok()?;
    Some(folder.join("EBWebView").join("Crashpad").join("reports"))
}

/// Where Tauri keeps the webviews' data, which it would give wry.
fn webview_data<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<PathBuf> {
    app.path().app_local_data_dir()
}
