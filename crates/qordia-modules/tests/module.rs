//! `parse` end to end: whole module manifests in, a checked `Module` or a list of issues out.
#![cfg(test)]

use qordia_core::Limit;
use qordia_manifest::Permission;
use qordia_modules::{Contributions, InterceptionPoint, Module, image_type, parse};
use serde_json::{Value, json};
use url::Url;

fn location() -> Url {
    Url::parse("file:///C:/desk/node_modules/@acme/audit/qordia-module.json").unwrap()
}

fn full() -> Value {
    json!({
        "id": "acme.audit",
        "version": "1.2.0",
        "engine": "^0.4.0",
        "title": "Audit log",
        "description": "Logs every broadcast.",
        "main": "dist/index.js",
        "permissions": ["windows.manage", "intents.resolve"],
        "window": {"width": 400, "height": 300, "frame": false, "alwaysOnTop": true, "taskbar": false,
            "focusable": false},
        "contributes": {
            "commands": [{"id": "acme.audit.show", "title": "Show audit log", "hotkey": "shift+ctrl+a", "tray": true}],
            "dockItems": [{"id": "acme.audit.dock", "title": "Audit", "icon": "icon.svg", "command": "acme.audit.show", "order": 5}],
            "settings": {"level": {"type": "string", "default": "all", "enum": ["all", "errors"]}},
            "intents": {"ViewAudit": {"contexts": ["fdc3.instrument"]}},
            "notificationActions": [{"id": "acme.audit.open", "title": "Open", "intent": "ViewAudit", "contexts": ["fdc3.instrument"]}],
            "interceptors": [{"id": "acme.audit.broadcasts", "on": "fdc3.broadcast"}]
        }
    })
}

fn module(manifest: &Value, at: &Url) -> Result<Module, Vec<String>> {
    parse(manifest.to_string().as_bytes(), at).map_err(|error| {
        let issues = error.issues().iter();
        issues
            .map(|i| format!("{}: {}", i.path, i.problem))
            .collect()
    })
}

fn issues(manifest: &Value) -> Vec<String> {
    module(manifest, &location()).unwrap_err()
}

#[test]
fn a_full_manifest_is_read_field_for_field() {
    let module = module(&full(), &location()).unwrap();
    assert_eq!(module.id.as_str(), "acme.audit");
    assert_eq!(module.version.to_string(), "1.2.0");
    assert!(module.engine.matches(&semver::Version::new(0, 4, 7)));
    assert_eq!(
        module.folder.as_str(),
        "file:///C:/desk/node_modules/@acme/audit/"
    );
    assert_eq!(
        module.main.as_str(),
        "file:///C:/desk/node_modules/@acme/audit/dist/index.js"
    );
    let asked = [Permission::WindowsManage, Permission::IntentsResolve];
    assert_eq!(module.permissions, asked.into_iter().collect());
    let window = module.window.unwrap();
    assert_eq!((window.size.width(), window.size.height()), (400, 300));
    let style = window.style;
    assert!(window.resizable && !style.frame && style.always_on_top && !style.taskbar);
    assert!(!window.focusable);
}

#[test]
fn a_full_manifests_contributions_are_read_field_for_field() {
    let module = module(&full(), &location()).unwrap();
    let contributes = &module.contributes;
    let command = &contributes.commands[0];
    assert_eq!(
        command.hotkey.as_ref().map(ToString::to_string).as_deref(),
        Some("Ctrl+Shift+A")
    );
    assert!(command.tray);
    let dock = &contributes.dock_items[0];
    assert_eq!(
        dock.icon.as_ref().map(Url::as_str),
        Some("file:///C:/desk/node_modules/@acme/audit/icon.svg")
    );
    assert_eq!(dock.order, 5);
    assert_eq!(contributes.settings["level"].default, "all");
    assert_eq!(
        contributes.intents["ViewAudit"].contexts,
        ["fdc3.instrument"]
    );
    assert_eq!(contributes.notification_actions[0].intent, "ViewAudit");
    assert_eq!(
        contributes.interceptors[0].on,
        InterceptionPoint::Fdc3Broadcast
    );
}

#[test]
fn a_minimal_manifest_shows_no_window_and_contributes_nothing() {
    let minimal =
        json!({"id": "a", "version": "0.1.0", "engine": "*", "title": "A", "main": "index.js"});
    let module = module(&minimal, &location()).unwrap();
    assert_eq!(module.window, None);
    assert_eq!(module.contributes, Contributions::default());
    assert!(module.permissions.is_empty());
}

#[test]
fn a_remote_module_keeps_its_files_on_its_origin() {
    let at = Url::parse("https://modules.acme.example/audit/qordia-module.json").unwrap();
    let module = module(&full(), &at).unwrap();
    assert_eq!(
        module.main.as_str(),
        "https://modules.acme.example/audit/dist/index.js"
    );
    let icon = module.contributes.dock_items[0].icon.as_ref().unwrap();
    assert_eq!(icon.as_str(), "https://modules.acme.example/audit/icon.svg");
}

#[test]
fn problems_are_reported_together_with_their_paths() {
    let mut bad = full();
    bad["id"] = json!("Acme.Audit");
    bad["version"] = json!("1.2");
    bad["engine"] = json!(">>0.4");
    bad["title"] = json!(" ");
    bad["main"] = json!("../other/index.js");
    bad["window"]["width"] = json!(1);
    let found = issues(&bad);
    let paths: Vec<&str> = found.iter().map(|i| i.split(':').next().unwrap()).collect();
    assert_eq!(
        paths,
        ["id", "version", "engine", "title", "main", "window"]
    );
}

#[test]
fn contributions_are_the_modules_own_and_well_formed() {
    let mut bad = full();
    let contributes = &mut bad["contributes"];
    contributes["commands"] = json!([
        {"id": "acme.audit.show", "title": "Show", "hotkey": "K"},
        {"id": "acme.audit.show", "title": "Again"},
        {"id": "other.show", "title": ""}
    ]);
    contributes["dockItems"][0]["command"] = json!("Not A Command");
    contributes["dockItems"][0]["icon"] = json!("file:///C:/elsewhere/icon.svg");
    contributes["notificationActions"][0]["contexts"] = json!([]);
    contributes["intents"] = json!({" ": {"contexts": ["fdc3.instrument"]}});
    contributes["settings"]["level"]["default"] = json!("none");
    assert_eq!(
        issues(&bad),
        [
            "contributes.commands[1].id: `acme.audit.show` is already the id of another in this list",
            "contributes.commands[2].id: `other.show` is not the module's id, a `.` and a lowercase name",
            "contributes.commands[0].hotkey: `K` is a key people type: add Ctrl, Alt or Meta, such as `Ctrl+K`",
            "contributes.commands[2].title: it is empty",
            "contributes.dockItems[0].command: `Not A Command` is not the id of a command",
            "contributes.dockItems[0].icon: `file:///C:/elsewhere/icon.svg` is outside the manifest's folder",
            "contributes.settings[\"level\"].default: the value is not one of those the setting allows",
            "contributes.intents[\" \"]: it is empty",
            "contributes.notificationActions[0].contexts: it is empty",
        ]
    );
}

#[test]
fn a_dock_icon_is_an_image_a_dock_shows() {
    let mut odd = full();
    odd["contributes"]["dockItems"][0]["icon"] = json!("icon.gif");
    assert_eq!(
        issues(&odd),
        [
            "contributes.dockItems[0].icon: `file:///C:/desk/node_modules/@acme/audit/icon.gif` is not an SVG, PNG, WebP or ICO image"
        ]
    );
    let url = |raw: &str| Url::parse(raw).unwrap();
    assert_eq!(
        image_type(&url("https://x.example/a/Icon.PNG")),
        Some("image/png")
    );
    assert_eq!(image_type(&url("file:///C:/m/icon")), None);
}

#[test]
fn main_must_be_a_file_in_the_folder() {
    for main in [
        "../x.js",
        "dist/",
        "https://cdn.acme.example/x.js",
        "/x.js",
        "",
        "#x",
        "?v=1",
        "index.js?v=1",
        "qordia-module.json",
    ] {
        let mut bad = full();
        bad["main"] = json!(main);
        let found = issues(&bad);
        assert_eq!(found.len(), 1, "{main}");
        assert!(
            found[0].starts_with(&format!("main: `{main}` is ")),
            "{found:?}"
        );
    }
}

#[test]
fn every_contribution_list_is_capped() {
    let max = Limit::ContributionsPerModule.max();
    let commands = |count: usize| {
        let each: Vec<Value> = (0..count)
            .map(|n| json!({"id": format!("acme.audit.c{n}"), "title": "C"}))
            .collect();
        let mut manifest = full();
        manifest["contributes"]["commands"] = json!(each);
        manifest
    };
    assert!(module(&commands(max), &location()).is_ok());
    let over = issues(&commands(max + 1));
    assert_eq!(
        over,
        [format!(
            "contributes.commands: contributions_per_module limit exceeded: {} is above the maximum of {max}",
            max + 1
        )]
    );
}

#[test]
fn structural_errors_point_to_the_module_schema() {
    let mut bad = full();
    bad["contributes"]["commands"][0]["key"] = json!("x");
    let error = parse(bad.to_string().as_bytes(), &location()).unwrap_err();
    assert_eq!(error.issues()[0].path, "contributes.commands[0].key");
    let missing = json!({"id": "a"});
    let error = parse(missing.to_string().as_bytes(), &location()).unwrap_err();
    assert_eq!(
        error.issues()[0].fix,
        "add the missing field (see schemas/module-manifest.v1.json)"
    );
}
