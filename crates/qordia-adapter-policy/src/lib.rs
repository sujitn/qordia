//! Machine policy from where each system keeps it: the registry on Windows, where Group Policy and
//! Intune write it; managed preferences on macOS, which an MDM profile sets; and
//! `/etc/qordia/policy.json` on Linux. Adapter: implements `qordia_policy::PolicySource`.
#![forbid(unsafe_code)]

mod file;
#[cfg(windows)]
mod registry;

use std::path::PathBuf;

use qordia_policy::{Level, PolicyError, PolicySource, Read};
use serde_json::Value;

/// Where one level of policy is kept.
#[derive(Debug, PartialEq, Eq)]
pub enum Place {
    /// Qordia's key of the registry, `Software\Policies\Qordia`, in this hive.
    #[cfg(windows)]
    Registry(Hive),
    /// A JSON file in the shape of `schemas/policy.v1.json`.
    Json(PathBuf),
    /// A property list, as macOS keeps managed preferences.
    Plist(PathBuf),
}

/// A hive of the registry.
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hive {
    /// `HKEY_LOCAL_MACHINE`.
    Machine,
    /// `HKEY_CURRENT_USER`.
    User,
}

/// Policy from where it is kept.
#[derive(Debug)]
pub struct StoredPolicy {
    machine: Place,
    user: Option<Place>,
}

impl StoredPolicy {
    /// The machine's policy from `machine`, and the user's from `user`.
    #[must_use]
    pub const fn new(machine: Place, user: Option<Place>) -> Self {
        Self { machine, user }
    }

    /// Policy where this system keeps it.
    #[must_use]
    pub fn of_this_system() -> Self {
        #[cfg(windows)]
        {
            let (machine, user) = (Place::Registry(Hive::Machine), Place::Registry(Hive::User));
            Self::new(machine, Some(user))
        }
        #[cfg(target_os = "macos")]
        {
            use qordia_types::policy_settings::PREFERENCE_DOMAIN;
            let file = format!("/Library/Managed Preferences/{PREFERENCE_DOMAIN}.plist");
            Self::new(Place::Plist(PathBuf::from(file)), None)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self::new(Place::Json(PathBuf::from("/etc/qordia/policy.json")), None)
        }
    }
}

impl PolicySource for StoredPolicy {
    fn read(&self) -> Result<Read, PolicyError> {
        let machine = read(Level::Machine, &self.machine)?;
        let user = match &self.user {
            Some(place) => read(Level::User, place)?,
            None => None,
        };
        Ok(Read { machine, user })
    }
}

fn read(level: Level, place: &Place) -> Result<Option<Value>, PolicyError> {
    let read = match place {
        #[cfg(windows)]
        Place::Registry(hive) => registry::read(*hive, qordia_types::policy_settings::REGISTRY_KEY),
        Place::Json(path) => file::json(path),
        Place::Plist(path) => file::plist(path),
    };
    read.map_err(|reason| PolicyError::Unreadable { level, reason })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_level_is_read_from_its_place() {
        let folder = tempfile::tempdir().unwrap();
        let (machine, user) = (
            folder.path().join("machine.json"),
            folder.path().join("user.json"),
        );
        std::fs::write(&machine, r#"{"DevToolsEnabled": false}"#).unwrap();
        let policy = StoredPolicy::new(
            Place::Json(machine.clone()),
            Some(Place::Json(user.clone())),
        );
        let read = policy.read().unwrap();
        assert_eq!(read.machine, Some(json!({ "DevToolsEnabled": false })));
        assert_eq!(read.user, None);
        std::fs::write(&user, "[").unwrap();
        let error = policy.read().unwrap_err();
        assert!(
            matches!(
                error,
                PolicyError::Unreadable {
                    level: Level::User,
                    ..
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn this_system_keeps_policy_where_its_tools_write_it() {
        let place = StoredPolicy::of_this_system().machine;
        #[cfg(windows)]
        assert_eq!(place, Place::Registry(Hive::Machine));
        #[cfg(target_os = "macos")]
        assert_eq!(
            place,
            Place::Plist(PathBuf::from(
                "/Library/Managed Preferences/dev.qordia.desktop.plist"
            ))
        );
        #[cfg(not(any(windows, target_os = "macos")))]
        assert_eq!(place, Place::Json(PathBuf::from("/etc/qordia/policy.json")));
    }
}
