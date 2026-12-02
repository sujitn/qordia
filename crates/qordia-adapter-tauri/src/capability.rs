//! Each app's access decision, as a Tauri capability added at start-up, before any window
//! opens. Built field by field, because `CapabilityBuilder` panics on a bad identifier.

use std::collections::BTreeSet;

use qordia_permissions::{Access, Command, Origin};
use tauri::ipc::RuntimeCapability;
use tauri::utils::acl::Identifier;
use tauri::utils::acl::capability::{
    Capability, CapabilityFile, CapabilityRemote, PermissionEntry,
};
use tauri::{Manager, Runtime};

use crate::launcher::LAUNCHER;
use crate::plugin::PLUGIN;
use crate::{AdapterError, window_pattern};

struct Granted(Capability);

impl RuntimeCapability for Granted {
    fn build(self) -> CapabilityFile {
        CapabilityFile::Capability(self.0)
    }
}

/// Puts every app's access in force, plus the built-in launcher's, from its own local page.
/// An app with no commands gets no capability.
///
/// # Errors
///
/// [`AdapterError::Grant`] when Tauri refuses a capability.
pub fn grant<R: Runtime, M: Manager<R>>(
    manager: &M,
    access: &[Access],
) -> Result<(), AdapterError> {
    let commands = qordia_permissions::launcher_commands();
    let launcher = capability(LAUNCHER, LAUNCHER.to_owned(), &Origin::Local, &commands);
    let apps = access.iter().filter(|a| !a.commands.is_empty()).map(|a| {
        let identifier = format!("app-{}", a.key);
        capability(&identifier, window_pattern(&a.key), &a.origin, &a.commands)
    });
    for granted in std::iter::once(launcher).chain(apps) {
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
            let urls = vec![format!("{origin}/*")];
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
        let origin = Origin::Remote("https://charts.acme.example".to_owned());
        let commands = BTreeSet::from(Command::ALL);
        let Granted(granted) =
            capability("app-chart", window_pattern(&key), &origin, &commands).unwrap();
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
        assert_eq!(names, ["qordia:allow-list-apps", "qordia:allow-launch-app"]);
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
