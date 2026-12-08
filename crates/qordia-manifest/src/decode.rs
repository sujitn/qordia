//! Stage 1: bytes to the generated record. Enforces the size cap before anything else,
//! accepts UTF-8 with or without a byte-order mark, then lets serde check the structure
//! against the types generated from the schema, keeping the JSON path of the first failure.

use qordia_core::Limit;
use serde::de::DeserializeOwned;
use serde_json::error::Category;

use crate::error::Issue;

const ROOT: &str = ".";

/// The schema of the platform manifest, which fixes point to.
pub(crate) const SCHEMA: &str = "schemas/platform-manifest.v1.json";

/// Decodes a manifest, platform or module, into `T`, a type generated from `schema`, the
/// repo-relative path of its JSON Schema. Sizes are capped at [`Limit::ManifestBytes`].
///
/// # Errors
///
/// The first [`Issue`] found: too large, not UTF-8, invalid JSON, or not of the schema's shape.
pub fn decode<T: DeserializeOwned>(bytes: &[u8], schema: &str) -> Result<T, Issue> {
    if let Err(error) = Limit::ManifestBytes.check(bytes.len()) {
        return Err(Issue::new(
            ROOT,
            error.to_string(),
            format!(
                "keep the manifest under {} bytes; move large data out of it",
                Limit::ManifestBytes.max()
            ),
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|error| {
        let problem = format!("the manifest is not UTF-8 text: {error}");
        Issue::new(ROOT, problem, "save the file as UTF-8")
    })?;
    // Windows PowerShell 5.1 writes UTF-8 with a byte-order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut json = serde_json::Deserializer::from_str(text);
    let record: T = serde_path_to_error::deserialize(&mut json)
        .map_err(|error| from_serde(&error.path().to_string(), error.inner(), schema))?;
    json.end()
        .map_err(|error| from_serde(ROOT, &error, schema))?;
    Ok(record)
}

fn from_serde(path: &str, error: &serde_json::Error, schema: &str) -> Issue {
    // A field named "" has an empty path.
    let path = if path.is_empty() { ROOT } else { path };
    let problem = error.to_string();
    let fix = match error.classify() {
        Category::Syntax => format!(
            "fix the JSON syntax at line {}, column {}",
            error.line(),
            error.column()
        ),
        Category::Eof => "the JSON ends early: close every `{` and `[`".to_owned(),
        Category::Data => data_fix(&problem, schema),
        Category::Io => "check that the file is readable UTF-8 text".to_owned(),
    };
    Issue::new(path, problem, fix)
}

/// A fix for a structural error, from serde's stable message prefixes.
fn data_fix(problem: &str, schema: &str) -> String {
    const FIXES: [(&str, &str); 3] = [
        (
            "unknown field",
            "remove the field, or correct its spelling to one of the expected fields",
        ),
        ("unknown variant", "use one of the expected values"),
        ("invalid type", "change the value to the expected type"),
    ];
    if problem.starts_with("missing field") {
        return format!("add the missing field (see {schema})");
    }
    FIXES
        .iter()
        .find(|(prefix, _)| problem.starts_with(prefix))
        .map_or_else(
            || format!("check the value against {schema}"),
            |(_, fix)| (*fix).to_owned(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_types::manifest_v1::PlatformManifest;

    fn platform(bytes: &[u8]) -> Result<PlatformManifest, Issue> {
        decode(bytes, SCHEMA)
    }

    fn issue(text: &str) -> Issue {
        platform(text.as_bytes()).unwrap_err()
    }

    const MINIMAL: &str = r#"{"platform": {"id": "d", "name": "D"}, "apps": []}"#;

    #[test]
    fn a_minimal_manifest_decodes() {
        let record = platform(MINIMAL.as_bytes()).unwrap();
        assert_eq!(record.platform.id, "d");
        assert_eq!(record.apps, []);
    }

    #[test]
    fn structural_errors_carry_the_json_path() {
        let typo = r#"{"platform": {"id": "d", "name": "D"},
            "apps": [{"appId": "a", "title": "A", "type": "web", "details": {"url": "x"}, "widow": {}}]}"#;
        let found = issue(typo);
        assert_eq!(found.path, "apps[0].widow");
        assert!(
            found
                .problem
                .starts_with("unknown field `widow`, expected one of"),
            "{found}"
        );
        assert!(found.fix.starts_with("remove the field"));

        let native = typo
            .replace(r#""web""#, r#""native""#)
            .replace(r#", "widow": {}"#, "");
        let found = issue(&native);
        assert_eq!(found.path, "apps[0].type");
        assert!(
            found
                .problem
                .starts_with("unknown variant `native`, expected `web`")
        );

        let found = issue(r#"{"platform": {"id": "d"}, "apps": []}"#);
        assert_eq!(
            (found.path.as_str(), found.fix.as_str()),
            (
                "platform",
                "add the missing field (see schemas/platform-manifest.v1.json)"
            )
        );

        assert_eq!(issue(r#"{"": 1}"#).path, ".", "a field with no name");

        let found = issue(r#"{"platform": {"id": 5, "name": "D"}, "apps": []}"#);
        assert_eq!(found.path, "platform.id");
        assert_eq!(found.fix, "change the value to the expected type");
    }

    #[test]
    fn syntax_errors_name_the_line_and_column() {
        let found = issue("{\n  \"platform\": {,\n}");
        assert_eq!(found.fix, "fix the JSON syntax at line 2, column 16");
        assert!(
            issue(r#"{"platform": {"#)
                .fix
                .starts_with("the JSON ends early")
        );
        let trailing = issue(&format!("{MINIMAL} x"));
        assert_eq!(trailing.path, ".");
        assert!(trailing.problem.starts_with("trailing characters"));
    }

    #[test]
    fn the_size_cap_applies_before_anything_else() {
        // At the cap the bytes pass the size check and fail the next one (UTF-8) at once.
        let max = Limit::ManifestBytes.max();
        let at_cap = platform(&vec![0xff; max]).unwrap_err();
        assert!(
            at_cap.problem.starts_with("the manifest is not UTF-8 text"),
            "{at_cap}"
        );
        let over = platform(&vec![0xff; max + 1]).unwrap_err();
        assert_eq!(over.path, ".");
        assert!(
            over.problem.starts_with("manifest_bytes limit exceeded"),
            "{over}"
        );
        assert_eq!(
            over.fix,
            "keep the manifest under 1048576 bytes; move large data out of it"
        );
    }

    #[test]
    fn a_byte_order_mark_is_accepted_and_bad_utf8_is_named() {
        let with_bom = format!("\u{feff}{MINIMAL}");
        assert!(platform(with_bom.as_bytes()).is_ok());
        let found = platform(&[b'{', 0xff, b'}']).unwrap_err();
        assert_eq!(found.path, ".");
        assert!(found.problem.starts_with("the manifest is not UTF-8 text"));
        assert_eq!(found.fix, "save the file as UTF-8");
    }

    #[test]
    fn unknown_messages_get_a_general_fix() {
        assert_eq!(
            data_fix("something new", "schemas/module-manifest.v1.json"),
            "check the value against schemas/module-manifest.v1.json"
        );
    }
}
