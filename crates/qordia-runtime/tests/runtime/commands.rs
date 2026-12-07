//! Commands and dock items that modules contribute: any module lists and runs them, and only the
//! module of a command handles it.

use std::fs;
use std::path::Path;

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_runtime::load_modules;
use qordia_types::ErrorCode;
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use qordia_windows::fakes::Request;

use crate::choosing::{heard, heard_by, signed_in_with, started, window};
use crate::support::{Answered, Desk, no_fetch, now};

/// A module with a command that the user may run from a dock.
pub(crate) fn audit() -> Value {
    json!({"id": "acme.audit", "version": "1.0.0", "engine": "*", "title": "Audit log",
        "main": "index.js", "contributes": {
            "commands": [{"id": "acme.audit.show", "title": "Show audit log", "hotkey": "ctrl+shift+a"}],
            "dockItems": [{"id": "acme.audit.dock", "title": "Audit", "icon": "icon.svg",
                "command": "acme.audit.show"}]}})
}

/// A module whose command the tray menu lists.
fn tools() -> Value {
    json!({"id": "acme.tools", "version": "1.0.0", "engine": "*", "title": "Tools",
        "main": "index.js", "contributes": {
            "commands": [{"id": "acme.tools.show", "title": "Show tools", "tray": true}]}})
}

/// What the page of a command is told when it runs.
pub(crate) fn told(command: &str) -> Value {
    json!({ "type": "command.run", "command": command })
}

/// A module that runs other modules' commands.
fn dock() -> Value {
    json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js"})
}

pub(crate) fn handle(desk: &Desk, from: &InstanceId, command: &str, listening: bool) -> Answered {
    let args = json!({ "command": command, "listening": listening });
    desk.call_module(from, Command::ListenCommand, &args)
}

fn run(desk: &Desk, from: &InstanceId, command: &str) -> Answered {
    desk.call_module(from, Command::RunCommand, &json!({ "command": command }))
}

/// A started desk with both modules: the audit log's window and the dock's.
fn modules() -> (Desk, InstanceId, InstanceId) {
    let (desk, opened) = started(&[audit(), dock()]);
    let (audit, dock) = (window(&opened, "acme.audit"), window(&opened, "acme.dock"));
    (desk, audit, dock)
}

#[test]
fn any_module_lists_the_commands_and_dock_items() {
    let (desk, _, dock) = modules();
    let commands = desk
        .call_module(&dock, Command::ListCommands, &json!({}))
        .ok();
    let show = json!({ "id": "acme.audit.show", "title": "Show audit log",
        "hotkey": "Ctrl+Shift+A", "module": "acme.audit" });
    assert_eq!(commands, json!([show]));
    // The test desk reads no icon, and a `file:` URL never reaches a page.
    let items = desk
        .call_module(&dock, Command::ListDockItems, &json!({}))
        .ok();
    let item = json!({ "id": "acme.audit.dock", "title": "Audit", "command": "acme.audit.show",
        "module": "acme.audit" });
    assert_eq!(items, json!([item]));
}

#[test]
fn a_run_command_reaches_the_page_that_handles_it() {
    let (desk, audit, dock) = modules();
    let (code, message) = run(&desk, &dock, "acme.audit.show").error();
    assert_eq!(code, ErrorCode::Unavailable);
    assert_eq!(
        message,
        "module `acme.audit` does not handle `acme.audit.show` now"
    );
    assert!(
        handle(&desk, &audit, "acme.audit.show", true)
            .ok()
            .is_null()
    );
    assert!(run(&desk, &dock, "acme.audit.show").ok().is_null());
    assert_eq!(heard_by(&desk, &audit), [told("acme.audit.show")]);

    handle(&desk, &audit, "acme.audit.show", false).ok();
    assert_eq!(
        run(&desk, &dock, "acme.audit.show").error().0,
        ErrorCode::Unavailable
    );
    handle(&desk, &audit, "acme.audit.show", true).ok();
    desk.runtime.page_left(&audit);
    assert_eq!(
        run(&desk, &dock, "acme.audit.show").error().0,
        ErrorCode::Unavailable
    );
}

#[test]
fn the_tray_lists_its_commands_and_runs_them_for_the_user() {
    let (desk, opened) = started(&[audit(), tools()]);
    let tools = window(&opened, "acme.tools");
    let listed = desk.runtime.tray_commands();
    let ids: Vec<&str> = listed.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["acme.tools.show"]);
    handle(&desk, &tools, "acme.tools.show", true).ok();
    desk.runtime.run_for_user("acme.tools.show");
    assert_eq!(heard_by(&desk, &tools), [told("acme.tools.show")]);
    assert_eq!(desk.notifier.take(), []);
    // The user hears of one nobody handles, or none at all.
    desk.runtime.run_for_user("acme.audit.show");
    desk.runtime.run_for_user("acme.tools.hide");
    assert_eq!(heard(&desk), []);
    assert_eq!(desk.host.take(), []);
    let not_run = |title: &str, why: &str| (title.to_owned(), format!("It did not run: {why}"));
    let unhandled = "module `acme.audit` does not handle `acme.audit.show` now";
    let unknown = "no module of the desk contributes the command `acme.tools.hide`";
    assert_eq!(
        desk.notifier.take(),
        [
            not_run("Show audit log", unhandled),
            not_run("acme.tools.hide", unknown)
        ]
    );
}

#[test]
fn a_command_the_user_runs_while_signed_out_shows_the_sign_in_page() {
    let (desk, opened) = signed_in_with(&[tools()]);
    let tools = window(&opened, "acme.tools");
    handle(&desk, &tools, "acme.tools.show", true).ok();
    desk.runtime.sign_out();
    desk.host.take();
    desk.events.take();
    desk.runtime.run_for_user("acme.tools.show");
    desk.runtime.show_home();
    // As it is, so a sign-in under way goes on.
    assert_eq!(
        desk.host.take(),
        [Request::RaiseSignIn, Request::RaiseSignIn]
    );
    assert_eq!(heard(&desk), []);
    assert_eq!(desk.notifier.take(), []);
}

#[test]
fn the_home_runs_the_first_command_of_the_tray_for_the_user() {
    let (desk, opened) = started(&[audit(), tools()]);
    let tools = window(&opened, "acme.tools");
    // Before its page handles it, the user hears why, and it does not run later.
    desk.runtime.show_home();
    assert_eq!(desk.notifier.take()[0].0, "Show tools");
    handle(&desk, &tools, "acme.tools.show", true).ok();
    assert_eq!(heard(&desk), []);
    desk.runtime.show_home();
    assert_eq!(heard_by(&desk, &tools), [told("acme.tools.show")]);
}

#[test]
fn a_second_start_shows_the_home_or_hands_on_its_sign_in_link() {
    let (desk, opened) = signed_in_with(&[tools()]);
    let tools = window(&opened, "acme.tools");
    handle(&desk, &tools, "acme.tools.show", true).ok();
    let exe = "qordia-shell.exe".to_owned();
    desk.runtime.on_second_start(core::slice::from_ref(&exe));
    assert_eq!(heard_by(&desk, &tools), [told("acme.tools.show")]);
    desk.runtime.sign_out();
    desk.host.take();
    let link = "qordia://auth?code=c&state=s".to_owned();
    desk.runtime.on_second_start(&[exe.clone(), link]);
    assert_eq!(desk.host.take(), []);
    desk.runtime.on_second_start(&[exe]);
    assert_eq!(desk.host.take(), [Request::RaiseSignIn]);
}

#[test]
fn a_desk_without_a_tray_command_has_only_the_sign_in_page_for_home() {
    let (desk, _) = started(&[audit()]);
    desk.host.take();
    desk.runtime.show_home();
    assert_eq!(desk.host.take(), []);
    assert_eq!(heard(&desk), []);

    let (desk, _) = signed_in_with(&[audit()]);
    desk.runtime.sign_out();
    desk.host.take();
    desk.runtime.show_home();
    assert_eq!(desk.host.take(), [Request::RaiseSignIn]);
}

#[test]
fn only_its_module_handles_a_command_and_unknown_ones_fail() {
    let (desk, opened) = started(&[audit(), dock()]);
    let dock = window(&opened, "acme.dock");
    let (code, message) = handle(&desk, &dock, "acme.audit.show", true).error();
    assert_eq!(code, ErrorCode::PermissionDenied);
    assert_eq!(
        message,
        "`acme.audit.show` is module `acme.audit`'s command, and only it handles it"
    );
    let (code, message) = run(&desk, &dock, "acme.audit.hide").error();
    assert_eq!(code, ErrorCode::NotFound);
    assert_eq!(
        message,
        "no module of the desk contributes the command `acme.audit.hide`"
    );
    let app = desk.call(
        &window(&opened, "blotter"),
        Command::ListCommands,
        &json!({}),
    );
    assert_eq!(app.error().0, ErrorCode::PermissionDenied);
}

#[test]
fn nothing_runs_while_the_desk_is_locked() {
    let (desk, opened) = signed_in_with(&[audit(), dock()]);
    let (audit, dock) = (window(&opened, "acme.audit"), window(&opened, "acme.dock"));
    handle(&desk, &audit, "acme.audit.show", true).ok();
    desk.idle();
    let locked = run(&desk, &dock, "acme.audit.show").error();
    assert_eq!(locked.0, ErrorCode::Unauthenticated);
    desk.come_back();
    assert!(run(&desk, &dock, "acme.audit.show").ok().is_null());
}

/// The icon of the audit log's dock item, once a desk in `root` loads the module, which is in
/// `root/modules/audit`.
fn loaded_icon(root: &Path) -> Option<String> {
    let desk = json!({"platform": {"id": "d", "name": "D"}, "apps": [],
        "modules": [{"source": "./modules/audit"}]});
    let location = Url::from_file_path(root.join("qordia.json")).unwrap();
    let manifest = qordia_manifest::parse(desk.to_string().as_bytes(), &location).unwrap();
    let version = Version::new(0, 1, 0);
    let (registry, left_out) = now(load_modules(&manifest, &version, &no_fetch(), None, false));
    assert!(left_out.is_empty(), "{left_out:?}");
    registry.icon("acme.audit.dock").map(ToString::to_string)
}

#[test]
fn a_dock_icon_in_the_module_folder_is_read_into_a_data_url() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("modules/audit");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("qordia-module.json"), audit().to_string()).unwrap();
    fs::write(folder.join("icon.svg"), "<svg/>").unwrap();
    let data = "data:image/svg+xml;base64,PHN2Zy8+";
    assert_eq!(loaded_icon(root.path()).as_deref(), Some(data));

    fs::write(folder.join("icon.svg"), vec![b'x'; 64 * 1024 + 1]).unwrap();
    assert_eq!(loaded_icon(root.path()), None, "a large icon is left out");
    fs::remove_file(folder.join("icon.svg")).unwrap();
    assert_eq!(loaded_icon(root.path()), None, "a missing icon is left out");
}
