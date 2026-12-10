//! The desktop around a desk: its tray, its icon, the prompt for desks opened from links,
//! start-up failure reports, and staying in the tray when the last window closes.

use std::sync::Arc;

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, Runtime};

use qordia_manifest::Manifest;
use qordia_runtime::Runtime as Desk;
use qordia_types::CommandInfo;

use crate::desk;

/// How the tray menu's item of a module's command starts its id; the command's id follows.
const COMMAND: &str = "command:";
const DIAGNOSTICS: &str = "diagnostics";
const SIGN_OUT: &str = "sign-out";
const QUIT: &str = "quit";

/// Adds the tray icon of the desk `manifest` describes: its name, with "(unmanaged)" when the
/// computer is `unmanaged` by machine policy, its `icon` (or the runtime's own), and a menu of the
/// modules' `commands`, then Collect diagnostics, which has `diagnose` collect them off the event
/// loop, then Sign out if users sign in, then Quit. A click shows the desk's home, and a
/// right-click the menu.
///
/// # Errors
///
/// When the menu or the tray icon cannot be created.
pub fn tray<R: Runtime, M: Manager<R>>(
    manager: &M,
    manifest: &Manifest,
    commands: &[CommandInfo],
    icon: Option<Image<'static>>,
    unmanaged: bool,
    diagnose: impl Fn(&Desk) + Send + Sync + 'static,
) -> tauri::Result<()> {
    let diagnose = Arc::new(diagnose);
    let menu = Menu::new(manager)?;
    for item in items(commands, manifest.auth().is_some()) {
        match item {
            Some((id, title)) => {
                menu.append(&MenuItem::with_id(manager, id, title, true, None::<&str>)?)?;
            }
            None => menu.append(&PredefinedMenuItem::separator(manager)?)?,
        }
    }
    let name = &manifest.platform().name;
    let tooltip = if unmanaged {
        format!("{name} (unmanaged)")
    } else {
        name.clone()
    };
    let mut tray = TrayIconBuilder::with_id("desk")
        .tooltip(tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                with_desk(tray.app_handle(), Desk::show_home);
            }
        })
        .on_menu_event(move |app, event| match event.id().as_ref() {
            DIAGNOSTICS => {
                let diagnose = Arc::clone(&diagnose);
                with_desk(app, move |desk| diagnose(desk));
            }
            SIGN_OUT => with_desk(app, Desk::sign_out),
            QUIT => with_desk(app, Desk::quit),
            id => {
                if let Some(command) = command_of(id) {
                    let command = command.to_owned();
                    with_desk(app, move |desk| desk.run_for_user(&command));
                }
            }
        });
    let icon = icon.or_else(|| manager.app_handle().default_window_icon().cloned());
    if let Some(icon) = icon {
        tray = tray.icon(icon);
    }
    tray.build(manager)?;
    Ok(())
}

/// The tray menu's items, in order: each module command's id and title, a line (`None`) after
/// them, then Collect diagnostics, then Sign out if users sign in, then Quit. A `&` in a title
/// shows as itself, rather than marking the key that picks the item.
fn items(commands: &[CommandInfo], signs_in: bool) -> Vec<Option<(String, String)>> {
    let mut items: Vec<_> = commands
        .iter()
        .map(|c| Some((format!("{COMMAND}{}", c.id), c.title.replace('&', "&&"))))
        .collect();
    if !items.is_empty() {
        items.push(None);
    }
    items.push(Some((
        DIAGNOSTICS.to_owned(),
        "Collect diagnostics".to_owned(),
    )));
    if signs_in {
        items.push(Some((SIGN_OUT.to_owned(), "Sign out".to_owned())));
    }
    items.push(Some((QUIT.to_owned(), "Quit".to_owned())));
    items
}

/// The command whose tray menu item is `id`, if it is a command's.
fn command_of(id: &str) -> Option<&str> {
    id.strip_prefix(COMMAND)
}

/// Has the runtime do `this`, off the event loop, which it may be waiting for.
pub fn with_desk<R: Runtime>(app: &AppHandle<R>, this: impl FnOnce(&Desk) + Send + 'static) {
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

/// Tells the user what happened, in a dialog: `Ok` as news, `Err` as a failure.
pub fn tell(told: &Result<String, String>) {
    match told {
        Ok(message) => dialog(rfd::MessageLevel::Info, message),
        Err(message) => dialog(rfd::MessageLevel::Error, message),
    }
}

/// Reports a failure to start: on stderr, and in a dialog in release builds, which have no
/// console on Windows.
pub fn report_failure(message: &str) {
    eprintln!("qordia: {message}");
    if cfg!(not(debug_assertions)) {
        dialog(rfd::MessageLevel::Error, message);
    }
}

/// Shows `message` in a dialog at `level`, until the user closes it.
fn dialog(level: rfd::MessageLevel, message: &str) {
    rfd::MessageDialog::new()
        .set_level(level)
        .set_title("Qordia")
        .set_description(message)
        .show();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_lists_the_commands_then_diagnostics_sign_out_and_quit() {
        let tools = CommandInfo {
            id: "acme.tools.show".to_owned(),
            title: "R&D tools".to_owned(),
            hotkey: None,
            module: "acme.tools".to_owned(),
        };
        let item = |id: &str, title: &str| Some((id.to_owned(), title.to_owned()));
        let listed = [
            item("command:acme.tools.show", "R&&D tools"),
            None,
            item("diagnostics", "Collect diagnostics"),
            item("sign-out", "Sign out"),
            item("quit", "Quit"),
        ];
        assert_eq!(items(&[tools], true), listed);
        assert_eq!(items(&[], false), [listed[2].clone(), item("quit", "Quit")]);
        assert_eq!(
            command_of("command:acme.tools.show"),
            Some("acme.tools.show")
        );
        assert_eq!(command_of(QUIT), None);
    }
}
