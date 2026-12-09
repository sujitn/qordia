//! Policy in a file: JSON, as on Linux, or a property list, as macOS keeps managed preferences.

use std::io::{Cursor, ErrorKind};
use std::path::Path;

use qordia_core::Limit;
use qordia_runtime::{ReadError, read_file};
use serde_json::Value;

/// The settings in the JSON file at `path`, or `None` when there is no such file.
pub(crate) fn json(path: &Path) -> Result<Option<Value>, String> {
    let Some(bytes) = bytes(path)? else {
        return Ok(None);
    };
    let settings = serde_json::from_slice(&bytes);
    settings
        .map(Some)
        .map_err(|error| format!("{} is not JSON: {error}", path.display()))
}

/// The settings in the property list at `path`, or `None` when there is no such file.
pub(crate) fn plist(path: &Path) -> Result<Option<Value>, String> {
    let Some(bytes) = bytes(path)? else {
        return Ok(None);
    };
    let not_settings = |why: String| {
        format!(
            "{} is not a property list of settings: {why}",
            path.display()
        )
    };
    let list =
        plist::Value::from_reader(Cursor::new(bytes)).map_err(|e| not_settings(e.to_string()))?;
    let dictionary = list
        .into_dictionary()
        .ok_or_else(|| not_settings("it is not a dictionary".to_owned()))?;
    let settings = dictionary
        .into_iter()
        .map(|(name, value)| (name, setting(value)));
    Ok(Some(Value::Object(settings.collect())))
}

/// A setting's value: one value, or a list of them. Anything deeper is null, which no setting
/// takes, so policy counts it as the setting's strictest.
fn setting(value: plist::Value) -> Value {
    match value {
        plist::Value::Array(items) => Value::Array(items.into_iter().map(scalar).collect()),
        other => scalar(other),
    }
}

fn scalar(value: plist::Value) -> Value {
    match value {
        plist::Value::Boolean(flag) => Value::Bool(flag),
        plist::Value::String(text) => Value::String(text),
        plist::Value::Integer(number) => number.as_signed().map_or(Value::Null, Value::from),
        _ => Value::Null,
    }
}

/// The bytes of the file at `path`, or `None` when there is no such file.
fn bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match read_file(path, Limit::PolicyBytes.max()) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(ReadError::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn written(name: &str, text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, text).unwrap();
        (folder, path)
    }

    #[test]
    fn a_json_file_holds_the_settings() {
        let (_folder, path) = written("policy.json", r#"{"DevToolsEnabled": false}"#);
        assert_eq!(
            json(&path).unwrap(),
            Some(json!({ "DevToolsEnabled": false }))
        );
        let (_folder, broken) = written("policy.json", "{");
        assert!(json(&broken).unwrap_err().contains("is not JSON"));
    }

    #[test]
    fn no_file_is_no_policy() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(json(&folder.path().join("policy.json")), Ok(None));
        assert_eq!(
            plist(&folder.path().join("dev.qordia.desktop.plist")),
            Ok(None)
        );
    }

    #[test]
    fn a_file_has_a_size_limit() {
        let padded = |len: usize| format!("{{}}{}", " ".repeat(len - 2));
        let (_folder, path) = written("policy.json", &padded(Limit::PolicyBytes.max()));
        assert_eq!(json(&path), Ok(Some(json!({}))));
        let (_folder, path) = written("policy.json", &padded(Limit::PolicyBytes.max() + 1));
        assert!(json(&path).unwrap_err().contains("larger than"));
    }

    #[test]
    fn a_property_list_holds_the_settings() {
        let (_folder, path) = written(
            "dev.qordia.desktop.plist",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>RequireSignedManifest</key><true/>
  <key>AllowedRuntimeVersions</key><string>&gt;=0.4</string>
  <key>AllowedModules</key><array><string>acme.*</string><integer>7</integer></array>
  <key>StateLocalMode</key><dict><key>deep</key><string>x</string></dict>
  <key>NotASetting</key><integer>1</integer>
</dict>
</plist>"#,
        );
        assert_eq!(
            plist(&path).unwrap(),
            Some(json!({
                "RequireSignedManifest": true,
                "AllowedRuntimeVersions": ">=0.4",
                "AllowedModules": ["acme.*", 7],
                "StateLocalMode": null,
                "NotASetting": 1,
            }))
        );
        let (_folder, broken) = written("x.plist", "<plist><array/></plist>");
        assert!(plist(&broken).unwrap_err().contains("not a dictionary"));
    }

    /// Managed preferences are often kept as binary property lists.
    #[test]
    fn a_binary_property_list_holds_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("dev.qordia.desktop.plist");
        let mut settings = plist::Dictionary::new();
        settings.insert("DevToolsEnabled".to_owned(), false.into());
        let list = vec![plist::Value::from("https://a.example/")];
        settings.insert("AllowedStateServices".to_owned(), list.into());
        plist::Value::from(settings).to_file_binary(&path).unwrap();
        assert_eq!(
            plist(&path).unwrap(),
            Some(json!({
                "DevToolsEnabled": false,
                "AllowedStateServices": ["https://a.example/"],
            }))
        );
    }
}
