//! The desktop around a desk: its tray, its icon, the prompt for desks opened from links,
//! start-up failure reports, and staying in the tray when the last window closes.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, Runtime};

use qordia_manifest::Manifest;
use qordia_runtime::Runtime as Desk;

use crate::desk;
use crate::launcher::show_launcher;

/// Adds the tray icon of the desk `manifest` describes: its name, its `icon` (or the runtime's
/// own), and the Show launcher and Quit items, with Sign out between them if users sign in.
///
/// # Errors
///
/// When the menu or the tray icon cannot be created.
pub fn tray<R: Runtime, M: Manager<R>>(
    manager: &M,
    manifest: &Manifest,
    icon: Option<Image<'static>>,
) -> tauri::Result<()> {
    let show = MenuItem::with_id(manager, "show", "Show launcher", true, None::<&str>)?;
    let quit = MenuItem::with_id(manager, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(manager, &[&show, &quit])?;
    if manifest.auth().is_some() {
        let sign_out = MenuItem::with_id(manager, "sign-out", "Sign out", true, None::<&str>)?;
        menu.insert(&sign_out, 1)?;
    }
    let mut tray = TrayIconBuilder::with_id("desk")
        .tooltip(&manifest.platform().name)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_launcher(app),
            "sign-out" => with_desk(app, Desk::sign_out),
            "quit" => with_desk(app, Desk::quit),
            _ => {}
        });
    let icon = icon.or_else(|| manager.app_handle().default_window_icon().cloned());
    if let Some(icon) = icon {
        tray = tray.icon(icon);
    }
    tray.build(manager)?;
    Ok(())
}

/// Has the runtime do `this`, off the event loop, which it may be waiting for.
fn with_desk<R: Runtime>(app: &AppHandle<R>, this: fn(&Desk)) {
    if let Some(desk) = desk(app) {
        tauri::async_runtime::spawn_blocking(move || this(&desk));
    }
}

/// The desk's icon from PNG or ICO bytes, or `None` to keep the runtime's own icon.
#[must_use]
pub fn icon(bytes: &[u8]) -> Option<Image<'static>> {
    Image::from_bytes(bytes)
        .inspect_err(|error| tracing::warn!(%error, "cannot decode the desk icon"))
        .ok()
}

/// Asks whether to open a desk that came from a `qordia://` link, which any web page can
/// open. The origin leads, because the desk's name is the manifest's own claim.
#[must_use]
pub fn confirm_link(origin: &str, name: &str) -> bool {
    let description = format!(
        "{origin} wants to open the desk \u{201c}{name}\u{201d}.\n\nOpen it only if you trust this site."
    );
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Open a desk from a link?")
        .set_description(description)
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show();
    answer == rfd::MessageDialogResult::Ok
}

/// Reports a failure to start: on stderr, and in a dialog in release builds, which have no
/// console on Windows.
pub fn report_failure(message: &str) {
    eprintln!("qordia: {message}");
    if cfg!(not(debug_assertions)) {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Qordia")
            .set_description(message)
            .show();
    }
}

/// The run-loop handler: closing the last window keeps the desk in the tray, and only an
/// explicit exit (Quit) ends it.
pub fn keep_running_in_tray<R: Runtime>(_app: &AppHandle<R>, event: RunEvent) {
    if let RunEvent::ExitRequested {
        code: None, api, ..
    } = event
    {
        api.prevent_exit();
    }
}
