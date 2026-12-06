//! Each app's and module's access decision, as a Tauri capability added at start-up, before any
//! window opens. Built field by field, because `CapabilityBuilder` panics on a bad identifier.

use std::collections::BTreeSet;
use std::str::FromStr;

use qordia_permissions::{Access, Command, Origin};
use qordia_windows::Kind;
use tauri::ipc::RuntimeCapability;
use tauri::utils::acl::Identifier;
use tauri::utils::acl::capability::{
    Capability, CapabilityFile, CapabilityRemote, PermissionEntry,
};
use tauri::utils::url::UrlPattern;
use tauri::{Manager, Runtime};

use crate::launcher::LAUNCHER;
use crate::plugin::PLUGIN;
use crate::resolver::RESOLVER;
use crate::{AdapterError, bundle_scheme, window_pattern};

struct Granted(Capability);

impl RuntimeCapability for Granted {
    fn build(self) -> CapabilityFile {
        CapabilityFile::Capability(self.0)
    }
}

/// Puts every app's and module's access in force, plus that of the built-in launcher and intent
/// resolver, each from its own local page.
///
/// # Errors
///
/// [`AdapterError::Grant`] when Tauri refuses a capability.
pub fn grant<R: Runtime, M: Manager<R>>(
    manager: &M,
    apps: &[Access],
    modules: &[Access],
) -> Result<(), AdapterError> {
    let commands = qordia_permissions::launcher_commands();
    let launcher = capability(LAUNCHER, LAUNCHER.to_owned(), &Origin::Local, &commands);
    let commands = qordia_permissions::resolver_commands();
    let windows = format!("{RESOLVER}*");
    let resolver = capability("resolver", windows, &Origin::Local, &commands);
    let apps = apps.iter().map(|access| (Kind::App, access));
    let modules = modules.iter().map(|access| (Kind::Module, access));
    let pages = apps.chain(modules).map(|(kind, a)| {
        let identifier = bundle_scheme(kind, &a.key);
        capability(
            &identifier,
            window_pattern(kind, &a.key),
            &a.origin,
            &a.commands,
        )
    });
    for granted in [launcher, resolver].into_iter().chain(pages) {
        let granted = granted?;
        let key = granted.0.identifier.clone();
        manager
            .add_capability(granted)
            .map_err(|error| AdapterError::Grant {
                key,
                reason: error.to_string(),
            })?;
    }
    Ok(())
}

fn capability(
    identifier: &str,
    windows: String,
    origin: &Origin,
    commands: &BTreeSet<Command>,
) -> Result<Granted, AdapterError> {
    let (local, remote) = match origin {
        Origin::Local => (true, None),
        Origin::Remote(origin) => {
            let urls = vec![origin_pattern(identifier, origin)?];
            (false, Some(CapabilityRemote { urls }))
        }
    };
    let permissions = commands
        .iter()
        .map(|command| permission(identifier, *command))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Granted(Capability {
        identifier: identifier.to_owned(),
        description: format!("IPC commands granted to {identifier}"),
        remote,
        local,
        windows: vec![windows],
        webviews: Vec::new(),
        permissions,
        platforms: None,
    }))
}

/// The URL pattern Tauri matches an app's pages with: its origin, any path. `URLPattern` syntax
/// in the host (the colons of an IPv6 address) is escaped, and the pattern is parsed here
/// with Tauri's own parser, which would otherwise panic on a pattern it cannot read.
fn origin_pattern(identifier: &str, origin: &url::Origin) -> Result<String, AdapterError> {
    let refuse = |reason: String| AdapterError::Grant {
        key: identifier.to_owned(),
        reason,
    };
    let url::Origin::Tuple(scheme, host, port) = origin else {
        return Err(refuse("an opaque origin has no URL pattern".to_owned()));
    };
    let mut pattern = format!("{scheme}://");
    for c in host.to_string().chars() {
        if ":*?+(){}\\".contains(c) {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    let default_port = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        _ => 0,
    };
    if *port != default_port {
        pattern.push(':');
        pattern.push_str(&port.to_string());
    }
    pattern.push_str("/*");
    UrlPattern::from_str(&pattern).map_err(|error| refuse(format!("`{pattern}`: {error}")))?;
    Ok(pattern)
}

/// `qordia:allow-<command>`, as the plugin's build script generates it.
fn permission(identifier: &str, command: Command) -> Result<PermissionEntry, AdapterError> {
    let name = format!("{PLUGIN}:allow-{}", command.name().replace('_', "-"));
    Identifier::try_from(name)
        .map(PermissionEntry::PermissionRef)
        .map_err(|error| AdapterError::Grant {
            key: identifier.to_owned(),
            reason: error.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_core::{AppId, AppKey};

    #[test]
    fn remote_apps_are_bound_to_their_origin_and_windows() {
        let key = AppKey::of(&AppId::parse("chart").unwrap()).unwrap();
        let origin = Origin::Remote(
            url::Url::parse("https://charts.acme.example/app")
                .unwrap()
                .origin(),
        );
        let commands = BTreeSet::from([Command::ListApps, Command::Fdc3ChooseIntent]);
        let Granted(granted) = capability(
            "app-chart",
            window_pattern(Kind::App, &key),
            &origin,
            &commands,
        )
        .unwrap();
        assert!(!granted.local);
        assert_eq!(
            granted.remote.unwrap().urls,
            ["https://charts.acme.example/*"]
        );
        assert_eq!(granted.windows, ["app:chart:*"]);
        let names: Vec<String> = granted
            .permissions
            .iter()
            .map(|p| p.identifier().get().to_owned())
            .collect();
        assert_eq!(
            names,
            ["qordia:allow-list-apps", "qordia:allow-fdc3-choose-intent"]
        );
    }

    #[test]
    fn origin_patterns_match_their_own_origin_only() {
        let cases = [
            (
                "https://charts.acme.example/",
                "https://charts.acme.example/*",
                "https://charts.acme.example:8443/",
            ),
            (
                "http://localhost:5173/",
                "http://localhost:5173/*",
                "http://localhost:5174/",
            ),
            (
                "http://[::1]:3000/",
                r"http://[\:\:1]:3000/*",
                "http://[::2]:3000/",
            ),
        ];
        for (page, expected, neighbour) in cases {
            let page = url::Url::parse(page).unwrap();
            let pattern = origin_pattern("app-x", &page.origin()).unwrap();
            assert_eq!(pattern, expected);
            let parsed = UrlPattern::from_str(&pattern).unwrap();
            assert!(
                parsed.test(&page.join("deep/page?x=1").unwrap()),
                "{pattern}"
            );
            assert!(
                !parsed.test(&url::Url::parse(neighbour).unwrap()),
                "{pattern} vs {neighbour}"
            );
        }
    }

    #[test]
    fn bundle_apps_get_local_access_only() {
        let commands = BTreeSet::from([Command::ListApps]);
        let Granted(granted) =
            capability("app-x", "app:x:*".to_owned(), &Origin::Local, &commands).unwrap();
        assert!(granted.local && granted.remote.is_none());
        assert_eq!(granted.permissions.len(), 1);
    }
}
