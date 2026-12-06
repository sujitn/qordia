//! What a module may do: what its manifest asks for, within the desk's ceiling for it. Each
//! refusal names the file to change.
#![cfg(test)]

use std::collections::BTreeMap;

use qordia_core::{AppId, Classify, ErrorCode};
use qordia_manifest::{ModuleEntry, ModuleSource, Permission};
use qordia_modules::{Listed, Loaded, Registry, parse};
use qordia_permissions::{Command, Principal, check_command, check_state, check_window};
use qordia_types::state_event_v1::StateScope;
use semver::Version;
use serde_json::json;
use url::Url;

/// The module `acme.dock`, asking for `asks`, with the desk's ceiling `ceiling`.
fn loaded(asks: &[&str], ceiling: Option<&[Permission]>) -> Loaded {
    let manifest = json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js", "permissions": asks});
    let at = Url::parse("file:///C:/desk/modules/dock/qordia-module.json").unwrap();
    let module = parse(manifest.to_string().as_bytes(), &at).unwrap();
    let entry = ModuleEntry {
        source: ModuleSource::Package("@acme/dock".to_owned()),
        permissions: ceiling.map(|ceiling| ceiling.iter().copied().collect()),
        settings: serde_json::Map::new(),
        hotkeys: BTreeMap::new(),
    };
    let listed = vec![Listed { entry, module }];
    let (registry, problems) = Registry::build(listed, &[], &Version::new(0, 1, 0));
    assert!(problems.is_empty(), "{problems:?}");
    registry.modules()[0].clone()
}

fn blotter() -> AppId {
    AppId::parse("blotter").unwrap()
}

#[test]
fn a_module_gets_what_its_manifest_asks_for() {
    let dock = loaded(&["apps.launch", "windows.manage"], None);
    let dock = Principal::Module(&dock);
    assert_eq!(check_command(dock, Command::LaunchApp), Ok(()));
    assert_eq!(check_window(dock, &blotter()), Ok(()));
    let denied = check_command(dock, Command::SignOut).unwrap_err();
    assert_eq!(
        denied.to_string(),
        "module `acme.dock` needs the `auth.signOut` permission in its qordia-module.json"
    );
    assert_eq!(denied.code(), ErrorCode::PermissionDenied);
}

#[test]
fn the_desk_ceiling_leaves_out_what_it_does_not_list() {
    let dock = loaded(
        &["apps.launch", "windows.manage"],
        Some(&[Permission::AppsLaunch]),
    );
    let dock = Principal::Module(&dock);
    assert_eq!(check_command(dock, Command::ListApps), Ok(()));
    let denied = check_window(dock, &blotter()).unwrap_err();
    assert_eq!(
        denied.to_string(),
        "module `acme.dock` needs the `windows.manage` permission in its entry's `permissions` in the desk's manifest"
    );
    let none = loaded(&["apps.launch"], Some(&[]));
    let refused = check_command(Principal::Module(&none), Command::LaunchApp);
    assert!(refused.unwrap_err().to_string().contains("desk's manifest"));
}

#[test]
fn a_module_has_its_own_state_and_no_app_only_commands() {
    let dock = loaded(&[], None);
    let dock = Principal::Module(&dock);
    for command in [Command::Fdc3Post, Command::GetState, Command::GetUser] {
        assert_eq!(check_command(dock, command), Ok(()), "{command:?}");
    }
    assert_eq!(check_state(dock, StateScope::App), Ok(()));
    let shared = check_state(dock, StateScope::User).unwrap_err();
    assert!(shared.to_string().contains("`state.shared`"), "{shared}");
    let token = check_command(dock, Command::GetToken).unwrap_err();
    assert_eq!(token.to_string(), "`get_token` is for apps, not modules");
    let reserved = check_command(dock, Command::AnswerChoice).unwrap_err();
    assert_eq!(
        reserved.to_string(),
        "`answer_choice` is for the runtime's own pages"
    );
}
