//! Definitions one schema in `schemas/` takes from another, by a `$ref` such as
//! `platform-manifest.v1.json#/definitions/Permission`, so that a concept has one type in each
//! language. typify reads one schema at a time, so each such definition is named in it, by an
//! empty definition that the type the other schema generates replaces: typify never reads it.
//! `tools/codegen-ts.mjs` replaces each such `$ref`, at the pointers found here, with the other
//! file's type, and imports it. Both keep the keywords beside the `$ref`, such as a description.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::dacp::{MAX_NODES, reference};
use crate::failure::{Failure, Result};
use crate::repo;

/// A definition taken from another schema.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Shared {
    /// Its name in `definitions`, which is also its type's name.
    pub(crate) name: String,
    /// The generated Rust module of the schema it comes from.
    pub(crate) module: String,
}

/// A schema made ready for the generators.
pub(crate) struct Inlined {
    /// For typify: each shared definition named in `definitions`, and referred to there.
    pub(crate) rust: Value,
    /// The definitions it shares, each once.
    pub(crate) shared: Vec<Shared>,
    /// Each `$ref` to a shared definition: its JSON pointer, and the definition's name.
    pub(crate) refs: Vec<(String, String)>,
}

/// A `$ref` into another schema: where it is in this one, the other's file, and the definition.
struct Foreign {
    pointer: String,
    file: String,
    name: String,
}

/// `schema`, read from `path`, made ready for the generators.
pub(crate) fn inline(root: &Path, path: &str, schema: Value) -> Result<Inlined> {
    let dir = Path::new(path)
        .parent()
        .map_or_else(String::new, |d| d.to_string_lossy().replace('\\', "/"));
    let mut rust = schema;
    let mut shared: Vec<Shared> = Vec::new();
    let mut refs = Vec::new();
    let mut sources: BTreeMap<String, Value> = BTreeMap::new();
    for Foreign {
        pointer,
        file,
        name,
    } in foreign_refs(&rust)?
    {
        let other = join(&dir, &file);
        let module = crate::codegen::module_name(&other);
        if let (Some(Value::Object(at)), Value::Object(local)) =
            (rust.pointer_mut(&pointer), reference(&name))
        {
            at.extend(local);
        }
        refs.push((pointer, name.clone()));
        if let Some(taken) = shared.iter().find(|s| s.name == name) {
            if taken.module != module {
                let why = "two schemas it refers to define it";
                return Err(Failure::new(format!("{path}: `{name}`: {why}")));
            }
            continue;
        }
        if !sources.contains_key(&other) {
            sources.insert(other.clone(), repo::json(root, &other)?);
        }
        check_defined(sources.get(&other), path, &other, &name)?;
        let definitions = rust
            .get_mut("definitions")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| Failure::new(format!("{path} has no `definitions` to copy into")))?;
        if definitions.contains_key(&name) {
            let why = format!("it defines `{name}` and refers to {other}'s");
            return Err(Failure::new(format!("{path}: {why}")));
        }
        definitions.insert(name.clone(), serde_json::json!({}));
        shared.push(Shared { name, module });
    }
    Ok(Inlined { rust, shared, refs })
}

/// Fails unless the schema `other`, which `path` refers to, has the definition `name`.
fn check_defined(source: Option<&Value>, path: &str, other: &str, name: &str) -> Result<()> {
    let found = source.and_then(|s| s.pointer(&format!("/definitions/{name}")));
    found
        .map(drop)
        .ok_or_else(|| Failure::new(format!("{path}: {other} has no definition `{name}`")))
}

/// `file`, relative to the folder `dir`, as a repo-relative path with no `.` or `..` in it.
pub(crate) fn join(dir: &str, file: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in file.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Every `$ref` in `schema` to a definition of another file.
fn foreign_refs(schema: &Value) -> Result<Vec<Foreign>> {
    let mut found = Vec::new();
    for (pointer, reference) in refs(schema)? {
        let Some((file, fragment)) = reference.split_once('#') else {
            continue;
        };
        let Some(name) = fragment.strip_prefix("/definitions/") else {
            continue;
        };
        if !file.is_empty() {
            let (file, name) = (file.to_owned(), name.to_owned());
            found.push(Foreign {
                pointer,
                file,
                name,
            });
        }
    }
    Ok(found)
}

/// Each `$ref` in `schema`, with the JSON pointer of the object that holds it, found with a
/// work list of at most [`MAX_NODES`] nodes rather than recursion.
fn refs(schema: &Value) -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    let mut work = vec![(String::new(), schema)];
    for _ in 0..MAX_NODES {
        let Some((pointer, value)) = work.pop() else {
            return Ok(found);
        };
        match value {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref") {
                    found.push((pointer.clone(), reference.clone()));
                }
                for (key, child) in map {
                    let key = key.replace('~', "~0").replace('/', "~1");
                    work.push((format!("{pointer}/{key}"), child));
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    work.push((format!("{pointer}/{i}"), child));
                }
            }
            _ => {}
        }
    }
    Err(Failure::new(format!(
        "a schema has more than {MAX_NODES} nodes"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn repo_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn a_definition_from_another_schema_is_copied_and_named() {
        let schema = json!({
            "properties": {
                "permissions": { "items": { "$ref": "platform-manifest.v1.json#/definitions/Permission" } },
                "again": { "$ref": "platform-manifest.v1.json#/definitions/Permission", "description": "Kept." },
                "own": { "$ref": "#/definitions/Own" }
            },
            "definitions": { "Own": { "type": "string" } }
        });
        let path = "schemas/module.json";
        let Inlined { rust, shared, refs } = inline(&repo_root(), path, schema).unwrap();
        let local = json!({ "$ref": "#/definitions/Permission" });
        assert_eq!(rust["properties"]["permissions"]["items"], local);
        let described = json!({ "$ref": "#/definitions/Permission", "description": "Kept." });
        assert_eq!(rust["properties"]["again"], described);
        assert_eq!(rust["properties"]["own"]["$ref"], "#/definitions/Own");
        assert_eq!(rust["definitions"]["Permission"], json!({}));
        let mut pointers: Vec<&str> = refs.iter().map(|(at, _)| at.as_str()).collect();
        pointers.sort_unstable();
        assert_eq!(
            pointers,
            ["/properties/again", "/properties/permissions/items"]
        );
        let module = "platform_manifest_v1".to_owned();
        let name = "Permission".to_owned();
        assert_eq!(shared, [Shared { name, module }]);
    }

    #[test]
    fn a_shared_definition_may_refer_to_others_of_its_schema() {
        let schema = json!({
            "items": { "$ref": "ipc/qordia/windows.v1.json#/definitions/WindowInfo" },
            "definitions": {}
        });
        let Inlined { rust, shared, .. } = inline(&repo_root(), "schemas/x.json", schema).unwrap();
        assert_eq!(rust["definitions"], json!({ "WindowInfo": {} }));
        let module = "ipc_qordia_windows_v1".to_owned();
        let name = "WindowInfo".to_owned();
        assert_eq!(shared, [Shared { name, module }]);
    }

    #[test]
    fn paths_resolve_against_the_schemas_folder() {
        assert_eq!(
            join("schemas", "platform-manifest.v1.json"),
            "schemas/platform-manifest.v1.json"
        );
        assert_eq!(
            join("schemas/ipc/qordia", "../../error.v1.json"),
            "schemas/error.v1.json"
        );
        assert_eq!(
            join("schemas/ipc", "./qordia/x.json"),
            "schemas/ipc/qordia/x.json"
        );
    }

    #[test]
    fn a_definition_of_its_own_by_that_name_fails() {
        let schema = json!({
            "items": { "$ref": "platform-manifest.v1.json#/definitions/Permission" },
            "definitions": { "Permission": { "type": "string" } }
        });
        let Err(failure) = inline(&repo_root(), "schemas/x.json", schema) else {
            panic!("a clash is refused");
        };
        assert!(
            failure.to_string().contains("it defines `Permission`"),
            "{failure}"
        );
    }

    #[test]
    fn a_missing_definition_fails() {
        let schema = json!({ "items": { "$ref": "platform-manifest.v1.json#/definitions/Nope" }, "definitions": {} });
        let Err(failure) = inline(&repo_root(), "schemas/x.json", schema) else {
            panic!("a missing definition is refused");
        };
        assert!(
            failure.to_string().contains("no definition `Nope`"),
            "{failure}"
        );
    }
}
