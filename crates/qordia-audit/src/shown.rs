//! JSON as diagnostics show it: a manifest or policy as text, without what may be secret.

use qordia_core::{CoreError, Limit, REDACTED, names_secret, redact};
use serde_json::Value;
use url::Url;

use crate::record::bare;

/// `value` as JSON for people to read: the value of each name that ends in `token`, whatever it
/// is, as `[redacted]`, each URL [`bare`], then all of it through [`redact`].
///
/// # Errors
///
/// [`CoreError::LimitExceeded`] when `value` holds more values than [`Limit::ManifestBytes`]
/// allows bytes, as no manifest or policy does.
pub fn shown(value: Value) -> Result<String, CoreError> {
    shown_within(value, Limit::ManifestBytes.max())
}

/// The manifest `bytes`, read as `qordia_manifest::parse` reads them, as [`shown`] shows it, with
/// each value of a module's `settings` as `[redacted]`, as a module may keep anything there.
///
/// # Errors
///
/// Why, for people to read, when the bytes are not JSON or are too large.
pub fn shown_manifest(bytes: &[u8]) -> Result<String, String> {
    let mut manifest = qordia_manifest::json(bytes).map_err(|issue| issue.to_string())?;
    let modules = manifest.get_mut("modules").and_then(Value::as_array_mut);
    for module in modules.into_iter().flatten() {
        match module.get_mut("settings") {
            Some(Value::Object(settings)) => {
                settings
                    .values_mut()
                    .for_each(|value| *value = REDACTED.into());
            }
            Some(other) => *other = REDACTED.into(),
            None => {}
        }
    }
    shown(manifest).map_err(|error| error.to_string())
}

/// As [`shown`], for `value` of at most `most` values.
fn shown_within(mut value: Value, most: usize) -> Result<String, CoreError> {
    let mut left = vec![&mut value];
    for _ in 0..most {
        match left.pop() {
            None => break,
            Some(Value::String(text)) => {
                if let Some(url) = url(text) {
                    *text = bare(&url);
                }
            }
            Some(Value::Array(items)) => left.extend(items),
            Some(Value::Object(fields)) => {
                left.extend(
                    fields
                        .iter_mut()
                        .filter_map(|(name, field)| unless_secret(name, field)),
                );
            }
            Some(_) => {}
        }
    }
    if !left.is_empty() {
        return Err(CoreError::LimitExceeded {
            limit: Limit::ManifestBytes,
            max: most,
            actual: most.saturating_add(left.len()),
        });
    }
    Ok(redact(&format!("{value:#}")))
}

/// `field`, unless `name` says it holds a secret: then it is hidden, whatever it is.
fn unless_secret<'a>(name: &str, field: &'a mut Value) -> Option<&'a mut Value> {
    if !names_secret(name) {
        return Some(field);
    }
    *field = REDACTED.into();
    None
}

/// The URL `text` is, if it is one with a host. A one-letter scheme is a Windows drive.
fn url(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    (url.has_host() && url.scheme().len() > 1).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `value` as [`shown`] shows it, read back.
    fn shown_json(value: Value) -> Value {
        serde_json::from_str(&shown(value).unwrap()).unwrap()
    }

    #[test]
    fn urls_keep_their_place_and_lose_their_secrets() {
        let policy = json!({
            "CrashReportUrl": "https://alice:hunter2@crash.acme.example:8443/api/7/minidump/?sentry_key=k#part",
            "AuditSinks": [{ "url": "syslog+tls://siem.acme.example:6514" }],
        });
        let text = shown(policy).unwrap();
        assert!(text.contains(r#""https://crash.acme.example:8443/api/7/minidump/""#));
        assert!(text.contains(r#""syslog+tls://siem.acme.example:6514""#));
        for gone in ["alice", "hunter2", "sentry_key", "part"] {
            assert!(!text.contains(gone), "{gone} in {text}");
        }
    }

    #[test]
    fn what_a_token_names_is_hidden_whatever_it_is() {
        let host = json!({
            "accessToken": "Bearer abc123",
            "token": 123,
            "idToken": { "value": "s3cr3t" },
            "refresh_token": ["s3cr3t"],
            "tokenUrl": "https://login.acme.example/token",
        });
        let shown = shown_json(json!({ "hostManifests": { "x": host } }));
        let hidden = json!({
            "accessToken": REDACTED,
            "token": REDACTED,
            "idToken": REDACTED,
            "refresh_token": REDACTED,
            "tokenUrl": "https://login.acme.example/token",
        });
        assert_eq!(shown["hostManifests"]["x"], hidden);
    }

    #[test]
    fn ordinary_values_stay() {
        let value = json!({
            "name": "Status: ok",
            "path": r"C:\desk\qordia.json",
            "width": 1200,
            "instance": "6f1c2b1e-8f43-4c1b-9d55-0a1b2c3d4e5f",
        });
        assert_eq!(shown(value.clone()).unwrap(), format!("{value:#}"));
    }

    #[test]
    fn a_long_word_is_hidden() {
        let text = shown(json!({ "note": format!("code=abc {}", "a".repeat(37)) })).unwrap();
        assert_eq!(
            text,
            format!("{:#}", json!({ "note": "code=[redacted] [redacted]" }))
        );
    }

    #[test]
    fn module_settings_are_hidden_and_their_names_kept() {
        let manifest = json!({
            "modules": [
                { "package": "@acme/feed", "settings": { "apiKey": "k", "retries": 3 } },
                { "package": "@acme/odd", "settings": "s" },
                { "package": "@acme/none" },
                "@acme/plain",
            ],
        });
        let text = shown_manifest(manifest.to_string().as_bytes()).unwrap();
        let shown: Value = serde_json::from_str(&text).unwrap();
        let modules = &shown["modules"];
        assert_eq!(
            modules[0]["settings"],
            json!({ "apiKey": REDACTED, "retries": REDACTED })
        );
        assert_eq!(modules[1]["settings"], json!(REDACTED));
        assert_eq!(modules[2], json!({ "package": "@acme/none" }));
        assert_eq!(modules[3], json!("@acme/plain"));
    }

    #[test]
    fn a_manifest_that_is_not_json_is_not_shown() {
        let why = shown_manifest(br#"{"modules": [{"settings": {"k": "s3cr3t"}}"#).unwrap_err();
        assert!(why.contains("EOF while parsing"), "{why}");
        assert!(!why.contains("s3cr3t"));
    }

    #[test]
    fn a_value_too_large_is_refused_not_shown() {
        let value = json!([[1, 2], 3]);
        assert!(shown_within(value.clone(), 5).is_ok());
        let error = shown_within(value, 4).unwrap_err();
        assert!(matches!(error, CoreError::LimitExceeded { .. }));
    }
}
