//! Policy in the registry, as Group Policy and Intune write it: each setting under one key, by its
//! name, held as `qordia_types::policy_settings` says. Windows matches names in any case.

use qordia_core::Limit;
use qordia_types::policy_settings::{Kind, SETTINGS};
use serde_json::{Map, Value};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};
use windows_result::HRESULT;

use crate::Hive;

/// What the registry answers for a key or value that is not there.
const NOT_FOUND: HRESULT = HRESULT::from_win32(2);

/// The settings under `key` in `hive`, or `None` when there is no such key.
pub(crate) fn read(hive: Hive, key: &str) -> Result<Option<Value>, String> {
    let root = match hive {
        Hive::Machine => LOCAL_MACHINE,
        Hive::User => CURRENT_USER,
    };
    let cannot = |at: &str, error: windows_result::Error| format!("cannot read {at}: {error}");
    let Some(policy) = found(root.open(key)).map_err(|error| cannot(key, error))? else {
        return Ok(None);
    };
    let mut settings = Map::new();
    for (name, kind) in SETTINGS {
        let value = setting(&policy, name, kind);
        let value = value.map_err(|error| cannot(&format!(r"{key}\{name}"), error))?;
        if let Some(value) = value {
            settings.insert(name.to_owned(), value);
        }
    }
    Ok(Some(Value::Object(settings)))
}

/// A setting, or `None` when it is not set. A list is set while the DWORD of its name is 1, or
/// while its subkey has entries.
fn setting(policy: &Key, name: &str, kind: Kind) -> windows_result::Result<Option<Value>> {
    let value = found(policy.get_value(name))?.map(|value| json(value, kind));
    if kind != Kind::List {
        return Ok(value);
    }
    let entries = match found(policy.open(name))? {
        Some(list) => entries(&list)?,
        None => Vec::new(),
    };
    Ok(match value {
        Some(mark) if mark == 1 => Some(Value::Array(entries)),
        None if !entries.is_empty() => Some(Value::Array(entries)),
        other => other,
    })
}

/// The entries of a list's subkey, named 1, 2, 3 and so on, up to the first name that is missing.
/// One more than a list may hold is read, so that policy reports the list as too long.
fn entries(list: &Key) -> windows_result::Result<Vec<Value>> {
    let mut entries = Vec::new();
    for place in 1..=Limit::PolicyEntries.max().saturating_add(1) {
        let Some(value) = found(list.get_value(place.to_string()))? else {
            break;
        };
        entries.push(json(value, Kind::Text));
    }
    Ok(entries)
}

/// A value as policy reads it: a flag's DWORD, 1 or 0, as true or false; any other number as a
/// number; a string as a string; anything else as null, which no setting takes.
fn json(value: windows_registry::Value, kind: Kind) -> Value {
    match value.ty() {
        Type::U32 | Type::U64 => match (kind, u64::try_from(value)) {
            (Kind::Flag, Ok(0)) => Value::Bool(false),
            (Kind::Flag, Ok(1)) => Value::Bool(true),
            (_, Ok(number)) => Value::from(number),
            (_, Err(_)) => Value::Null,
        },
        Type::String | Type::ExpandString => {
            String::try_from(value).map_or(Value::Null, Value::String)
        }
        _ => Value::Null,
    }
}

/// `None` for a key or value that is not there.
fn found<T>(result: windows_result::Result<T>) -> windows_result::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde_json::json;

    use super::*;

    /// A key of its own under `HKCU\Software`, removed with all it holds when dropped.
    struct Scratch(String);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            Self(format!(
                r"Software\QordiaTest-policy-{}-{n}",
                std::process::id()
            ))
        }

        fn key(&self) -> Key {
            CURRENT_USER.create(&self.0).unwrap()
        }

        fn read(&self) -> Option<Value> {
            read(Hive::User, &self.0).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ignored = CURRENT_USER.remove_tree(&self.0);
        }
    }

    fn list(key: &Key, name: &str, entries: &[(&str, &str)]) -> Key {
        let list = key.create(name).unwrap();
        for (place, entry) in entries {
            list.set_string(place, entry).unwrap();
        }
        list
    }

    #[test]
    fn no_key_is_no_policy() {
        assert_eq!(Scratch::new().read(), None);
    }

    #[test]
    fn settings_are_read_by_name_as_group_policy_writes_them() {
        let scratch = Scratch::new();
        let key = scratch.key();
        key.set_u32("requiresignedmanifest", 1).unwrap();
        key.set_u32("DevToolsEnabled", 2).unwrap();
        key.set_u32("RequireModuleIntegrity", 0).unwrap();
        key.set_string("AllowedRuntimeVersions", ">=0.4").unwrap();
        key.set_u32("OfflineGraceMinutes", 480).unwrap();
        key.set_u32("NotASetting", 1).unwrap();
        key.set_u32("AllowedManifestUrls", 1).unwrap();
        let urls = [
            ("2", "https://b.example/"),
            ("1", "https://a.example/"),
            ("4", "https://after-a-gap.example/"),
        ];
        list(&key, "AllowedManifestUrls", &urls);
        assert_eq!(
            scratch.read(),
            Some(json!({
                "RequireSignedManifest": true,
                "DevToolsEnabled": 2,
                "RequireModuleIntegrity": false,
                "AllowedRuntimeVersions": ">=0.4",
                "OfflineGraceMinutes": 480,
                "AllowedManifestUrls": ["https://a.example/", "https://b.example/"],
            }))
        );
    }

    #[test]
    fn a_list_is_set_by_its_mark_or_its_entries() {
        let scratch = Scratch::new();
        let key = scratch.key();
        key.set_u32("AllowedModules", 1).unwrap();
        list(&key, "AllowedModules", &[]);
        list(&key, "AllowedStateServices", &[]);
        list(&key, "ManifestSigningKeys", &[("1", "{}")]);
        key.set_u32("AllowedModuleRegistries", 0).unwrap();
        list(
            &key,
            "AllowedModuleRegistries",
            &[("1", "https://a.example/")],
        );
        assert_eq!(
            scratch.read(),
            Some(json!({
                "AllowedModules": [],
                "ManifestSigningKeys": ["{}"],
                "AllowedModuleRegistries": 0,
            }))
        );
    }

    #[test]
    fn a_value_of_another_type_is_null() {
        let scratch = Scratch::new();
        let key = scratch.key();
        key.set_bytes("DevToolsEnabled", Type::Bytes, &[1]).unwrap();
        key.set_multi_string("AllowedModules", &["acme.*", "qordia.*"])
            .unwrap();
        list(&key, "AllowedStateServices", &[])
            .set_u32("1", 7)
            .unwrap();
        assert_eq!(
            scratch.read(),
            Some(json!({
                "DevToolsEnabled": null,
                "AllowedModules": null,
                "AllowedStateServices": [7],
            }))
        );
    }

    #[test]
    fn a_list_is_read_to_one_past_its_limit() {
        let scratch = Scratch::new();
        let key = scratch.key();
        key.set_u32("AllowedModules", 1).unwrap();
        let entries = key.create("AllowedModules").unwrap();
        let max = Limit::PolicyEntries.max();
        for place in 1..=max + 5 {
            entries
                .set_string(place.to_string(), format!("acme.m{place}"))
                .unwrap();
        }
        let read = scratch.read().unwrap();
        let modules = read["AllowedModules"].as_array().unwrap();
        assert_eq!(modules.len(), max + 1);
        assert_eq!(modules[max], json!(format!("acme.m{}", max + 1)));
    }
}
