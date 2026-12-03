//! Turns manifest permissions into decisions: which IPC commands an app may call, whose windows
//! it may see and control, and which files of a static bundle a request may read.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. The runtime applies these
//! decisions to every call, and the Tauri adapter translates them into capabilities and file
//! reads.
#![forbid(unsafe_code)]

mod bundle;
mod command;

use std::collections::BTreeSet;

use qordia_core::{AppId, AppKey, Classify, ErrorCode};
use qordia_manifest::{App, AppSource, Permission};

pub use bundle::{PathRejection, bundle_file};
pub use command::Command;

/// Why an app may not do what it asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Denied {
    /// Its manifest entry lacks a permission.
    #[error("app `{app}` needs the `{needs}` permission in the desk's manifest")]
    Permission {
        /// The app.
        app: AppId,
        /// The permission that would allow it.
        needs: Permission,
    },
    /// Only the runtime's own windows may call the command.
    #[error("`{}` is not for apps", .0.name())]
    Reserved(Command),
}

impl Classify for Denied {
    fn code(&self) -> ErrorCode {
        ErrorCode::PermissionDenied
    }
}

/// Who may call a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grant {
    /// Every app: the FDC3 API, the standard contract between a desktop agent and its apps,
    /// and what an app may do with its own windows.
    Everyone,
    /// Apps that list this permission.
    Listed(Permission),
    /// The built-in intent resolver.
    Resolver,
}

const fn grant(command: Command) -> Grant {
    match command {
        Command::ListApps | Command::LaunchApp => Grant::Listed(Permission::AppsLaunch),
        Command::AnswerChoice => Grant::Resolver,
        Command::Fdc3Connect
        | Command::Fdc3Post
        | Command::Fdc3ChooseIntent
        | Command::CloseWindow
        | Command::CurrentWindow
        | Command::FocusWindow
        | Command::GetManifest
        | Command::ListWindows
        | Command::MoveWindow
        | Command::ResizeWindow
        | Command::WatchEvents => Grant::Everyone,
    }
}

/// Whether `app` may call `command` at all. [`check_window`] decides for which windows.
///
/// # Errors
///
/// [`Denied`] when it may not.
pub fn check_command(app: &App, command: Command) -> Result<(), Denied> {
    match grant(command) {
        Grant::Everyone => Ok(()),
        Grant::Listed(permission) => listed(app, permission),
        Grant::Resolver => Err(Denied::Reserved(command)),
    }
}

/// Whether `app` may see, control and hear from the windows of the app `owner`: its own
/// always, and any other's with `windows.manage`.
///
/// # Errors
///
/// [`Denied`] when it may not.
pub fn check_window(app: &App, owner: &AppId) -> Result<(), Denied> {
    if app.id == *owner {
        return Ok(());
    }
    listed(app, Permission::WindowsManage)
}

fn listed(app: &App, permission: Permission) -> Result<(), Denied> {
    if app.permissions.contains(&permission) {
        return Ok(());
    }
    Err(Denied::Permission {
        app: app.id.clone(),
        needs: permission,
    })
}

/// The commands the built-in launcher page gets: it lists the desk's apps and launches them,
/// as `apps.launch` allows. Until M6 the launcher is part of the runtime, not an app.
#[must_use]
pub fn launcher_commands() -> BTreeSet<Command> {
    granted(Grant::Listed(Permission::AppsLaunch))
}

/// The commands the built-in intent resolver page gets: it answers the choice it shows, and
/// nothing else. Until M6 the resolver is part of the runtime, not an app.
#[must_use]
pub fn resolver_commands() -> BTreeSet<Command> {
    granted(Grant::Resolver)
}

fn granted(wanted: Grant) -> BTreeSet<Command> {
    let commands = Command::ALL.into_iter();
    commands
        .filter(|command| grant(*command) == wanted)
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

/// The access an app gets: the commands [`check_command`] allows it, from its own origin only.
#[must_use]
pub fn decide(app: &App) -> Access {
    let origin = match &app.source {
        AppSource::Bundle { .. } => Origin::Local,
        AppSource::Remote(url) => Origin::Remote(url.origin()),
    };
    let commands = Command::ALL.into_iter();
    let commands = commands.filter(|command| check_command(app, *command).is_ok());
    Access {
        key: app.key.clone(),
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
        let access = decide(&app("chart/index.html", ""));
        assert_eq!(access.key.as_str(), "chart-app");
        assert_eq!(access.origin, Origin::Local);
        assert_eq!(access.commands, granted(Grant::Everyone));
        assert!(access.commands.contains(&Command::Fdc3Connect));
        assert!(access.commands.contains(&Command::MoveWindow));
    }

    #[test]
    fn a_remote_app_is_bound_to_its_own_origin() {
        let url = "https://charts.acme.example:8443/app/?x=1";
        let access = decide(&app(url, r#""apps.launch""#));
        let origin = Url::parse("https://charts.acme.example:8443")
            .unwrap()
            .origin();
        assert_eq!(access.origin, Origin::Remote(origin));
        assert!(access.commands.is_superset(&launcher_commands()));
        let default_port = decide(&app("https://charts.acme.example/", ""));
        let origin = Url::parse("https://charts.acme.example").unwrap().origin();
        assert_eq!(default_port.origin, Origin::Remote(origin));
    }

    #[test]
    fn a_denied_command_names_the_permission_it_needs() {
        let chart = app("chart/index.html", "");
        let denied = check_command(&chart, Command::LaunchApp).unwrap_err();
        assert_eq!(
            denied.to_string(),
            "app `Chart.App` needs the `apps.launch` permission in the desk's manifest"
        );
        assert_eq!(denied.code(), ErrorCode::PermissionDenied);
        let reserved = check_command(&chart, Command::AnswerChoice).unwrap_err();
        assert_eq!(reserved.to_string(), "`answer_choice` is not for apps");
    }

    #[test]
    fn an_app_manages_its_own_windows_and_others_only_with_permission() {
        let (own, other) = (
            AppId::parse("Chart.App").unwrap(),
            AppId::parse("news").unwrap(),
        );
        let chart = app("chart/index.html", r#""apps.launch""#);
        assert_eq!(check_window(&chart, &own), Ok(()));
        let needs = Permission::WindowsManage;
        let denied = Denied::Permission {
            app: own.clone(),
            needs,
        };
        assert_eq!(check_window(&chart, &other), Err(denied));
        let dock = app("chart/index.html", r#""windows.manage""#);
        assert_eq!(check_window(&dock, &other), Ok(()));
    }

    #[test]
    fn the_built_in_pages_get_their_own_commands_only() {
        let launching = BTreeSet::from([Command::ListApps, Command::LaunchApp]);
        assert_eq!(launcher_commands(), launching);
        let answering = BTreeSet::from([Command::AnswerChoice]);
        assert_eq!(resolver_commands(), answering);
    }
}
