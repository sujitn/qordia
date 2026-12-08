//! What a module may do: what its manifest asks for, within the desk's ceiling for it. Each
//! refusal names the file to change.
#![cfg(test)]

use qordia_core::{AppId, Classify, ErrorCode};
use qordia_manifest::Permission;
use qordia_modules::fakes::listed;
use qordia_modules::{Loaded, Registry, parse};
use qordia_permissions::{Command, Origin, Principal, check_command, check_window, decide};
use semver::Version;
use serde_json::json;
use url::Url;

/// The module `acme.dock`, asking for `asks`, with the desk's ceiling `ceiling`.
fn loaded(asks: &[&str], ceiling: Option<&[Permission]>) -> Loaded {
    let manifest = json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js", "permissions": asks});
    let at = Url::parse("file:///C:/desk/modules/dock/qordia-module.json").unwrap();
    let mut listed = listed(parse(manifest.to_string().as_bytes(), &at).unwrap());
    listed.entry.permissions = ceiling.map(|ceiling| ceiling.iter().copied().collect());
    let (registry, problems) = Registry::build(vec![listed], &[], &Version::new(0, 1, 0));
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
fn a_module_has_fdc3_and_no_app_only_commands() {
    let dock = loaded(&[], None);
    let dock = Principal::Module(&dock);
    assert_eq!(check_command(dock, Command::Fdc3Post), Ok(()));
    for command in [Command::GetToken, Command::GetState, Command::GetUser] {
        let refused = check_command(dock, command).unwrap_err().to_string();
        assert_eq!(
            refused,
            format!("`{}` is for apps, not modules", command.name())
        );
    }
    let reserved = check_command(dock, Command::SignIn).unwrap_err();
    assert_eq!(
        reserved.to_string(),
        "`sign_in` is for the runtime's own pages"
    );
    for (command, permission) in [
        (Command::ListenChoices, "intents.resolve"),
        (Command::ReserveEdge, "screen.reserve"),
    ] {
        let unasked = check_command(dock, command).unwrap_err();
        assert_eq!(
            unasked.to_string(),
            format!(
                "module `acme.dock` needs the `{permission}` permission in its qordia-module.json"
            )
        );
    }
}

#[test]
fn a_module_may_call_its_commands_and_those_a_permission_could_grant_on_its_own_local_page() {
    let dock = loaded(&["apps.launch"], Some(&[Permission::AppsLaunch]));
    let access = decide(Principal::Module(&dock));
    assert_eq!(access.key.as_str(), "acme-dock");
    assert_eq!(access.origin, Origin::Local);
    for (command, allowed) in [
        (Command::ShowWindow, true),
        (Command::ListMonitors, true),
        (Command::ReserveEdge, true),
        (Command::GetSession, true),
        (Command::LaunchApp, true),
        (Command::Fdc3Post, true),
        // The runtime refuses it, naming the file to change.
        (Command::SignOut, true),
        (Command::GetToken, false),
        (Command::SignIn, false),
    ] {
        assert_eq!(access.commands.contains(&command), allowed, "{command:?}");
    }
}
