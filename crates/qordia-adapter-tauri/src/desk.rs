//! The desktop around a desk: its tray, its icon, the prompt for desks opened from links,
//! start-up failure reports, and staying in the tray when the last window closes.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent, Runtime};

use crate::launcher::show_launcher;

/// Adds the desk's tray icon, with the desk's `name`, its `icon` (or the runtime's own), and
/// the Show launcher and Quit items.
///
/// # Errors
///
/// When the menu or the tray icon cannot be created.
pub fn tray<R: Runtime, M: Manager<R>>(
    manager: &M,
    name: &str,
    icon: Option<Image<'static>>,
) -> tauri::Result<()> {
    let show = MenuItem::with_id(manager, "show", "Show launcher", true, None::<&str>)?;
    let quit = MenuItem::with_id(manager, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(manager, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("desk")
        .tooltip(name)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_launcher(app),
            "quit" => app.exit(0),
            _ => {}
        });
    let icon = icon.or_else(|| manager.app_handle().default_window_icon().cloned());
    if let Some(icon) = icon {
        tray = tray.icon(icon);
    }
    tray.build(manager)?;
    Ok(())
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
