//! Turns manifest permissions into decisions: which IPC commands an app or a module may call,
//! whose windows it may see and control, whose state it may use, and which files of a static
//! bundle a request may read.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. The runtime applies these
//! decisions to every call, and the Tauri adapter translates them into capabilities and file
//! reads.
#![forbid(unsafe_code)]

mod bundle;
mod command;

use std::collections::BTreeSet;

use qordia_core::{AppId, AppKey, Classify, ErrorCode};
use qordia_manifest::{App, AppSource, Permission, for_modules_only};
use qordia_modules::{Loaded, ModuleId};
use qordia_types::state_event_v1::StateScope;

pub use bundle::{PathRejection, bundle_file};
pub use command::Command;

/// Who calls: one of the desk's apps, or one of its modules.
#[derive(Clone, Copy, Debug)]
pub enum Principal<'a> {
    /// An app, with the permissions its entry in the desk's manifest lists.
    App(&'a App),
    /// A module, with the permissions it asks for within the desk's ceiling.
    Module(&'a Loaded),
}

impl<'a> From<&'a App> for Principal<'a> {
    fn from(app: &'a App) -> Self {
        Self::App(app)
    }
}

/// Why an app or a module may not do what it asked. Each names the file to change.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Denied {
    /// An app's entry in the desk's manifest lacks a permission.
    #[error("app `{app}` needs the `{needs}` permission in the desk's manifest")]
    Permission {
        /// The app.
        app: AppId,
        /// The permission that would allow it.
        needs: Permission,
    },
    /// A module's manifest does not ask for a permission.
    #[error("module `{module}` needs the `{needs}` permission in its qordia-module.json")]
    NotAsked {
        /// The module.
        module: ModuleId,
        /// The permission that would allow it.
        needs: Permission,
    },
    /// A module asks for a permission that the desk's entry for it leaves out.
    #[error(
        "module `{module}` needs the `{needs}` permission in its entry's `permissions` in the desk's manifest"
    )]
    Ceiling {
        /// The module.
        module: ModuleId,
        /// The permission that would allow it.
        needs: Permission,
    },
    /// Only apps may call the command.
    #[error("`{}` is for apps, not modules", .0.name())]
    AppsOnly(Command),
    /// Only modules may call the command.
    #[error("`{}` is for modules, not apps", .0.name())]
    ModulesOnly(Command),
    /// Only the runtime's own windows may call the command.
    #[error("`{}` is for the runtime's own pages", .0.name())]
    Reserved(Command),
    /// The runtime's sign-in page only signs the user in or out.
    #[error("the sign-in page cannot call `{}`", .0.name())]
    NotForSignIn(Command),
}

impl Classify for Denied {
    fn code(&self) -> ErrorCode {
        ErrorCode::PermissionDenied
    }
}

/// Who may call a command.
enum Grant {
    /// Every app and module: the FDC3 API, the standard contract between a desktop agent and
    /// its apps, and the windows [`check_window`] allows.
    Everyone,
    /// Every app, but no module: what concerns an app's own window and manifest entry, the
    /// app's state, the user and access tokens. Modules keep only their settings, and learn
    /// nothing of the user.
    Apps,
    /// Every module, but no app: what concerns a module's own window and settings, and the
    /// commands and dock items the desk's modules contribute.
    Modules,
    /// Apps and modules granted this permission.
    Listed(Permission),
    /// The runtime's own pages.
    BuiltIn,
}

const fn grant(command: Command) -> Grant {
    match command {
        Command::ListApps | Command::LaunchApp => Grant::Listed(Permission::AppsLaunch),
        Command::SignOut => Grant::Listed(Permission::AuthSignOut),
        Command::JoinChannel => Grant::Listed(Permission::ChannelsManage),
        Command::SaveWorkspace
        | Command::RestoreWorkspace
        | Command::ListWorkspaces
        | Command::DeleteWorkspace
        | Command::SetDefaultWorkspace => Grant::Listed(Permission::WorkspacesManage),
        Command::AnswerChoice | Command::ListenChoices => Grant::Listed(Permission::IntentsResolve),
        Command::ListenNotifications | Command::ShowOnSystem => {
            Grant::Listed(Permission::NotificationsManage)
        }
        Command::GetSession | Command::SignIn | Command::CancelSignIn => Grant::BuiltIn,
        Command::CurrentWindow
        | Command::DeleteState
        | Command::GetManifest
        | Command::GetSavedState
        | Command::GetState
        | Command::GetToken
        | Command::GetUser
        | Command::SaveAppState
        | Command::SetState => Grant::Apps,
        Command::ShowWindow
        | Command::ListMonitors
        | Command::ListCommands
        | Command::ListenCommand
        | Command::RunCommand
        | Command::ListDockItems
        | Command::GetSetting
        | Command::SetSetting => Grant::Modules,
        Command::CreateNotification
        | Command::CurrentModule
        | Command::Fdc3Connect
        | Command::Fdc3Post
        | Command::Fdc3ChooseIntent
        | Command::CloseWindow
        | Command::FocusWindow
        | Command::ListWindows
        | Command::MoveWindow
        | Command::ResizeWindow
        | Command::WatchEvents => Grant::Everyone,
    }
}

/// The permission a manifest must list to call `command`, if one does.
#[must_use]
pub const fn listed_permission(command: Command) -> Option<Permission> {
    match grant(command) {
        Grant::Listed(permission) => Some(permission),
        _ => None,
    }
}

/// Whether `who` may call `command` at all. [`check_window`] decides for which windows, and
/// [`check_state`] for which state.
///
/// # Errors
///
/// [`Denied`] when it may not.
pub fn check_command(who: Principal<'_>, command: Command) -> Result<(), Denied> {
    match (grant(command), who) {
        (Grant::Everyone, _)
        | (Grant::Apps, Principal::App(_))
        | (Grant::Modules, Principal::Module(_)) => Ok(()),
        (Grant::Apps, Principal::Module(_)) => Err(Denied::AppsOnly(command)),
        (Grant::Modules, Principal::App(_)) => Err(Denied::ModulesOnly(command)),
        (Grant::Listed(permission), Principal::App(_)) if for_modules_only(permission) => {
            Err(Denied::ModulesOnly(command))
        }
        (Grant::Listed(permission), who) => listed(who, permission),
        (Grant::BuiltIn, _) => Err(Denied::Reserved(command)),
    }
}

/// Whether `who` may see, control and hear from the windows of the app `owner`: an app its own
/// always, and any app's with `windows.manage`.
///
/// # Errors
///
/// [`Denied`] when it may not.
pub fn check_window(who: Principal<'_>, owner: &AppId) -> Result<(), Denied> {
    match who {
        Principal::App(app) if app.id == *owner => Ok(()),
        who => listed(who, Permission::WindowsManage),
    }
}

/// Whether `who` may use the state in `scope`: its own always, and what apps share with
/// `state.shared`.
///
/// # Errors
///
/// [`Denied`] when it may not.
pub fn check_state(who: Principal<'_>, scope: StateScope) -> Result<(), Denied> {
    match scope {
        StateScope::App => Ok(()),
        StateScope::User | StateScope::Team | StateScope::Machine => {
            listed(who, Permission::StateShared)
        }
    }
}

fn listed(who: Principal<'_>, needs: Permission) -> Result<(), Denied> {
    match who {
        Principal::App(app) if app.permissions.contains(&needs) => Ok(()),
        Principal::Module(loaded) if loaded.granted.contains(&needs) => Ok(()),
        Principal::App(app) => Err(Denied::Permission {
            app: app.id.clone(),
            needs,
        }),
        Principal::Module(loaded) => {
            let module = loaded.module.id.clone();
            if loaded.module.permissions.contains(&needs) {
                Err(Denied::Ceiling { module, needs })
            } else {
                Err(Denied::NotAsked { module, needs })
            }
        }
    }
}

/// Whether the runtime's own sign-in page may call `command`: those for the runtime's own pages,
/// and signing out.
///
/// # Errors
///
/// [`Denied::NotForSignIn`] when it may not.
pub fn check_sign_in(command: Command) -> Result<(), Denied> {
    match (grant(command), command) {
        (Grant::BuiltIn, _) | (_, Command::SignOut) => Ok(()),
        _ => Err(Denied::NotForSignIn(command)),
    }
}

/// The commands [`check_sign_in`] allows.
#[must_use]
pub fn sign_in_commands() -> BTreeSet<Command> {
    let commands = Command::ALL.into_iter();
    commands
        .filter(|&command| check_sign_in(command).is_ok())
        .collect()
}

/// Where an app's commands may be called from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The app's own bundle origin, which the runtime serves.
    Local,
    /// Pages on this network origin only: scheme, host and port, such as
    /// `https://charts.acme.example`.
    Remote(url::Origin),
}

/// What one app may do over IPC: these commands, from its windows, on its origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    /// The app's key, which names its windows.
    pub key: AppKey,
    /// Where the commands may be called from.
    pub origin: Origin,
    /// The commands granted.
    pub commands: BTreeSet<Command>,
}

/// The access an app or a module gets, from its own origin only: the commands
/// [`check_command`] allows it. A module also gets those a permission could grant it, so that
/// calling one without the permission reaches the runtime, whose refusal names the file to
/// change. A module's page is the runtime's, so local, even for a module from a URL.
#[must_use]
pub fn decide(who: Principal<'_>) -> Access {
    let (key, origin) = match who {
        Principal::App(app) => match &app.source {
            AppSource::Bundle { .. } => (&app.key, Origin::Local),
            AppSource::Remote(url) => (&app.key, Origin::Remote(url.origin())),
        },
        Principal::Module(loaded) => (loaded.module.id.key(), Origin::Local),
    };
    let commands = Command::ALL.into_iter();
    let commands = commands.filter(|command| match (who, grant(*command)) {
        (Principal::Module(_), Grant::Listed(_)) => true,
        _ => check_command(who, *command).is_ok(),
    });
    Access {
        key: key.clone(),
        origin,
        commands: commands.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use url::Url;

    fn app(url: &str, permissions: &str) -> App {
        let text = format!(
            r#"{{"platform": {{"id": "d", "name": "D"}}, "apps": [{{"appId": "Chart.App", "title": "Chart", "type": "web",
                "details": {{"url": "{url}"}}, "permissions": [{permissions}]}}]}}"#
        );
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let manifest = qordia_manifest::parse(text.as_bytes(), &location).unwrap();
        manifest.apps()[0].clone()
    }

    #[test]
    fn an_app_without_permissions_gets_fdc3_and_its_own_windows() {
        let access = decide((&app("chart/index.html", "")).into());
        assert_eq!(access.key.as_str(), "chart-app");
        assert_eq!(access.origin, Origin::Local);
        for (command, allowed) in [
            (Command::Fdc3Connect, true),
            (Command::MoveWindow, true),
            (Command::GetToken, true),
            (Command::LaunchApp, false),
            (Command::SignOut, false),
            (Command::SignIn, false),
            (Command::ShowWindow, false),
            (Command::ListMonitors, false),
            (Command::CurrentModule, true),
        ] {
            assert_eq!(access.commands.contains(&command), allowed, "{command:?}");
        }
    }

    #[test]
    fn a_remote_app_is_bound_to_its_own_origin() {
        let url = "https://charts.acme.example:8443/app/?x=1";
        let access = decide((&app(url, r#""apps.launch""#)).into());
        let origin = Url::parse("https://charts.acme.example:8443")
            .unwrap()
            .origin();
        assert_eq!(access.origin, Origin::Remote(origin));
        assert!(access.commands.contains(&Command::LaunchApp));
        let default_port = decide((&app("https://charts.acme.example/", "")).into());
        let origin = Url::parse("https://charts.acme.example").unwrap().origin();
        assert_eq!(default_port.origin, Origin::Remote(origin));
    }

    #[test]
    fn a_denied_command_names_the_permission_it_needs() {
        let chart = app("chart/index.html", "");
        let denied = check_command((&chart).into(), Command::LaunchApp).unwrap_err();
        assert_eq!(
            denied.to_string(),
            "app `Chart.App` needs the `apps.launch` permission in the desk's manifest"
        );
        assert_eq!(denied.code(), ErrorCode::PermissionDenied);
        let for_modules = check_command((&chart).into(), Command::AnswerChoice).unwrap_err();
        assert_eq!(
            for_modules.to_string(),
            "`answer_choice` is for modules, not apps"
        );
        let reserved = check_command((&chart).into(), Command::SignIn).unwrap_err();
        assert_eq!(
            reserved.to_string(),
            "`sign_in` is for the runtime's own pages"
        );
    }

    #[test]
    fn an_app_manages_its_own_windows_and_others_only_with_permission() {
        let (own, other) = (
            AppId::parse("Chart.App").unwrap(),
            AppId::parse("news").unwrap(),
        );
        let chart = app("chart/index.html", r#""apps.launch""#);
        let chart = Principal::App(&chart);
        assert_eq!(check_window(chart, &own), Ok(()));
        let needs = Permission::WindowsManage;
        let denied = Denied::Permission {
            app: own.clone(),
            needs,
        };
        assert_eq!(check_window(chart, &other), Err(denied));
        let dock = app("chart/index.html", r#""windows.manage""#);
        assert_eq!(check_window((&dock).into(), &other), Ok(()));
    }

    #[test]
    fn the_sign_in_page_gets_the_session_calls_only() {
        let session = [
            Command::GetSession,
            Command::SignIn,
            Command::CancelSignIn,
            Command::SignOut,
        ];
        assert_eq!(sign_in_commands(), BTreeSet::from(session));
        let refused = check_sign_in(Command::ListApps).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "the sign-in page cannot call `list_apps`"
        );
    }
}
