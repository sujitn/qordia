//! Turns manifest permissions into capability decisions, and decides which files of a
//! static bundle a request may read.
//!
//! Domain crate: pure Rust with no Tauri, no I/O and no async runtime. The Tauri adapter
//! only translates these decisions into capabilities and file reads.
#![forbid(unsafe_code)]

mod bundle;

use std::collections::BTreeSet;

use qordia_core::AppKey;
use qordia_manifest::{App, AppSource, Permission};

pub use bundle::{PathRejection, bundle_file};

/// An IPC command the platform exposes to apps: the one list of them. The Tauri adapter's
/// build script generates an `allow-<command>` permission for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Command {
    /// List the desk's apps.
    ListApps,
    /// Launch an app.
    LaunchApp,
    /// Connect the window's FDC3 agent proxy to the desktop agent.
    Fdc3Connect,
    /// Send one FDC3 message to the desktop agent.
    Fdc3Post,
    /// Ask the user which app should handle a raised intent.
    Fdc3ChooseIntent,
    /// Close the calling window, as `window.close()` does in a browser.
    CloseWindow,
    /// Give the user's answer to the choice the resolver window shows.
    AnswerChoice,
}

impl Command {
    /// Every command.
    pub const ALL: [Self; 7] = [
        Self::ListApps,
        Self::LaunchApp,
        Self::Fdc3Connect,
        Self::Fdc3Post,
        Self::Fdc3ChooseIntent,
        Self::CloseWindow,
        Self::AnswerChoice,
    ];

    /// The command's IPC name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ListApps => "list_apps",
            Self::LaunchApp => "launch_app",
            Self::Fdc3Connect => "fdc3_connect",
            Self::Fdc3Post => "fdc3_post",
            Self::Fdc3ChooseIntent => "fdc3_choose_intent",
            Self::CloseWindow => "close_window",
            Self::AnswerChoice => "answer_choice",
        }
    }
}

/// The commands every app gets, whatever its manifest lists: the FDC3 API, the standard
/// contract between a desktop agent and its apps, and closing its own window.
pub const BASELINE: [Command; 4] = [
    Command::Fdc3Connect,
    Command::Fdc3Post,
    Command::Fdc3ChooseIntent,
    Command::CloseWindow,
];

/// The commands a permission grants.
#[must_use]
pub const fn commands(permission: Permission) -> &'static [Command] {
    match permission {
        Permission::AppsLaunch => &[Command::ListApps, Command::LaunchApp],
    }
}

/// The commands the built-in launcher page gets: it lists the desk's apps and launches them,
/// as `apps.launch` allows. Until M6 the launcher is part of the runtime, not an app.
#[must_use]
pub fn launcher_commands() -> BTreeSet<Command> {
    commands(Permission::AppsLaunch).iter().copied().collect()
}

/// The commands the built-in intent resolver page gets: it answers the choice it shows, and
/// nothing else. Until M6 the resolver is part of the runtime, not an app.
#[must_use]
pub fn resolver_commands() -> BTreeSet<Command> {
    BTreeSet::from([Command::AnswerChoice])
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
    /// The commands granted: at least the [`BASELINE`].
    pub commands: BTreeSet<Command>,
}

/// The access an app gets: the [`BASELINE`] plus exactly the commands its listed permissions
/// grant, from its own origin only.
#[must_use]
pub fn decide(app: &App) -> Access {
    let origin = match &app.source {
        AppSource::Bundle { .. } => Origin::Local,
        AppSource::Remote(url) => Origin::Remote(url.origin()),
    };
    let listed = app
        .permissions
        .iter()
        .flat_map(|permission| commands(*permission).iter().copied());
    let commands = BASELINE.into_iter().chain(listed).collect();
    Access {
        key: app.key.clone(),
        origin,
        commands,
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
    fn an_app_without_permissions_gets_the_baseline_only() {
        let access = decide(&app("chart/index.html", ""));
        assert_eq!(access.key.as_str(), "chart-app");
        assert_eq!(access.origin, Origin::Local);
        assert_eq!(access.commands, BTreeSet::from(BASELINE));
    }

    #[test]
    fn a_remote_app_is_bound_to_its_own_origin() {
        let access = decide(&app(
            "https://charts.acme.example:8443/app/?x=1",
            r#""apps.launch""#,
        ));
        let origin = Url::parse("https://charts.acme.example:8443")
            .unwrap()
            .origin();
        assert_eq!(access.origin, Origin::Remote(origin));
        let launching = [Command::ListApps, Command::LaunchApp];
        let expected: BTreeSet<_> = BASELINE.into_iter().chain(launching).collect();
        assert_eq!(access.commands, expected);
        let default_port = decide(&app("https://charts.acme.example/", ""));
        let origin = Url::parse("https://charts.acme.example").unwrap().origin();
        assert_eq!(default_port.origin, Origin::Remote(origin));
    }

    #[test]
    fn the_launcher_lists_and_launches_apps() {
        let expected = BTreeSet::from([Command::ListApps, Command::LaunchApp]);
        assert_eq!(launcher_commands(), expected);
    }

    #[test]
    fn every_command_is_granted_by_some_permission_and_named_once() {
        let granted: BTreeSet<Command> = commands(Permission::AppsLaunch)
            .iter()
            .copied()
            .chain(BASELINE)
            .chain(resolver_commands())
            .collect();
        assert_eq!(granted, BTreeSet::from(Command::ALL));
        assert!(resolver_commands().is_disjoint(&BTreeSet::from(BASELINE)));
        let names: BTreeSet<&str> = Command::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(names.len(), Command::ALL.len());
    }
}
