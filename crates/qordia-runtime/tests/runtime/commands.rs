//! Commands and dock items that modules contribute: any module lists and runs them, and only the
//! module of a command handles it.

use std::fs;
use std::path::Path;

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_runtime::{Caller, load_modules};
use qordia_types::ErrorCode;
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use crate::choosing::{heard_by, started, window};
use crate::support::{
    Answered, Desk, desk_with_modules, manifest_with_sign_in, no_fetch, now, signed_in_on,
};

/// A module with a command that the user may run from a dock.
fn audit() -> Value {
    json!({"id": "acme.audit", "version": "1.0.0", "engine": "*", "title": "Audit log",
        "main": "index.js", "contributes": {
            "commands": [{"id": "acme.audit.show", "title": "Show audit log", "hotkey": "ctrl+shift+a"}],
            "dockItems": [{"id": "acme.audit.dock", "title": "Audit", "icon": "icon.svg",
                "command": "acme.audit.show"}]}})
}

/// A module that runs other modules' commands.
fn dock() -> Value {
    json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js"})
}

fn call(desk: &Desk, from: &InstanceId, command: Command, args: &Value) -> Answered {
    desk.call_as(&Caller::Module(from.clone()), command, args)
}

fn handle(desk: &Desk, from: &InstanceId, command: &str, listening: bool) -> Answered {
    let args = json!({ "command": command, "listening": listening });
    call(desk, from, Command::ListenCommand, &args)
}

fn run(desk: &Desk, from: &InstanceId, command: &str) -> Answered {
    call(
        desk,
        from,
        Command::RunCommand,
        &json!({ "command": command }),
    )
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
    let commands = call(&desk, &dock, Command::ListCommands, &json!({})).ok();
    let show = json!({ "id": "acme.audit.show", "title": "Show audit log",
        "hotkey": "Ctrl+Shift+A", "module": "acme.audit" });
    assert_eq!(commands, json!([show]));
    // The test desk reads no icon, and a `file:` URL never reaches a page.
    let items = call(&desk, &dock, Command::ListDockItems, &json!({})).ok();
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
    let told = json!({ "type": "command.run", "command": "acme.audit.show" });
    assert_eq!(heard_by(&desk, &audit), [told]);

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
    let desk = desk_with_modules(manifest_with_sign_in(), &[audit(), dock()]);
    let opened = signed_in_on(&desk).into_iter();
    let opened: Vec<_> = opened
        .map(|spec| (spec.app.to_string(), spec.instance))
        .collect();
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
    let (registry, left_out) = now(load_modules(&manifest, &version, &no_fetch(), None));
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
