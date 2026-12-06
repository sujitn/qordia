//! Rewrites the bundled FDC3 schema for typify: every `$ref` points into the one `definitions`
//! map, and what typify mishandles is changed into what it reads.

use serde_json::{Map, Value, json};

use crate::failure::{Failure, Result};

/// Upper bound on the nodes visited in one schema (Power of 10, rule 2). The FDC3 bundle, the
/// largest, has about 3,000.
pub(crate) const MAX_NODES: usize = 100_000;

/// A `$ref` to the definition `name` of the same schema.
pub(crate) fn reference(name: &str) -> Value {
    json!({ "$ref": format!("#/definitions/{name}") })
}

/// `raiseIntentRequest.schema.json` becomes `RaiseIntentRequest`.
pub(super) fn type_name(file: &str) -> String {
    let stem = file.strip_suffix(super::SUFFIX).unwrap_or(file);
    let mut chars = stem.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// Visits every schema in `schema` (a work-list, not recursion) and fixes each one. A work
/// item is a schema, or an array of schemas, and whether its title is kept: it is for a
/// definition, or an alternative of a union, whose title typify uses as a name.
pub(super) fn rewrite(schema: &mut Value) -> Result {
    let mut work = vec![(schema, true)];
    for _ in 0..MAX_NODES {
        let Some((value, named)) = work.pop() else {
            return Ok(());
        };
        match value {
            Value::Object(map) => {
                fix(map, named)?;
                children(map, &mut work);
            }
            Value::Array(items) => work.extend(items.iter_mut().map(|item| (item, named))),
            _ => {}
        }
    }
    Err(Failure::new(format!(
        "the FDC3 schema has more than {MAX_NODES} nodes; raise MAX_NODES if that is intended"
    )))
}

/// Adds the schemas inside a schema to the work-list.
fn children<'a>(map: &'a mut Map<String, Value>, work: &mut Vec<(&'a mut Value, bool)>) {
    for (key, child) in map.iter_mut() {
        match (key.as_str(), child) {
            ("definitions" | "$defs", Value::Object(schemas)) => {
                work.extend(schemas.values_mut().map(|schema| (schema, true)));
            }
            ("properties" | "patternProperties", Value::Object(schemas)) => {
                work.extend(schemas.values_mut().map(|schema| (schema, false)));
            }
            ("enum" | "const" | "required" | "examples" | "default", _) => {}
            (key, child) => work.push((child, key == "oneOf")),
        }
    }
}

/// Fixes one schema:
/// - `format` is dropped: typify pulls in chrono for `date-time`;
/// - per-file ids are dropped;
/// - `if`, `then` and `else` are dropped: typify cannot read them;
/// - titles are dropped unless `named`: typify turns them into type names, and FINOS reuses
///   some;
/// - `anyOf` becomes `oneOf`: typify reads `anyOf` as a struct of optional flattened parts,
///   which serde cannot read when the parts deny unknown fields. As `oneOf` it becomes an enum
///   serde tries in order, which means the same as long as every option is a closed object.
fn fix(map: &mut Map<String, Value>, named: bool) -> Result {
    for key in ["format", "$id", "if", "then", "else"] {
        map.remove(key);
    }
    if !named {
        map.remove("title");
    }
    if let Some(any_of) = map.remove("anyOf") {
        if !closed_objects(&any_of) {
            return Err(Failure::new(
                "an FDC3 `anyOf` has an option that is not an object with \
                 `additionalProperties: false`, so it cannot be read as `oneOf`",
            ));
        }
        map.insert("oneOf".to_owned(), any_of);
    }
    if let Some(Value::String(target)) = map.get_mut("$ref") {
        *target = local(target);
    }
    Ok(())
}

fn closed_objects(options: &Value) -> bool {
    options.as_array().is_some_and(|options| {
        options
            .iter()
            .all(|option| option.get("additionalProperties") == Some(&Value::Bool(false)))
    })
}

/// `api.schema.json#/definitions/AppIdentifier`, `#/$defs/X` and `common.schema.json#/$defs/X`
/// become `#/definitions/<name>`; a whole file becomes its type name, so
/// `../context/context.schema.json` becomes `Context`.
fn local(target: &str) -> String {
    let (file, fragment) = target.split_once('#').unwrap_or((target, ""));
    let name = fragment
        .strip_prefix("/$defs/")
        .or_else(|| fragment.strip_prefix("/definitions/"))
        .map_or_else(
            || type_name(file.rsplit('/').next().unwrap_or(file)),
            str::to_owned,
        );
    format!("#/definitions/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_point_into_one_map() {
        assert_eq!(local("#/$defs/X"), "#/definitions/X");
        assert_eq!(
            local("api.schema.json#/definitions/AppIdentifier"),
            "#/definitions/AppIdentifier"
        );
        assert_eq!(
            local("common.schema.json#/$defs/RequestUuid"),
            "#/definitions/RequestUuid"
        );
        assert_eq!(
            local("../context/context.schema.json"),
            "#/definitions/Context"
        );
        assert_eq!(
            local("raiseIntentResponse.schema.json"),
            "#/definitions/RaiseIntentResponse"
        );
    }

    #[test]
    fn rewriting_reaches_nested_schemas_only() {
        let mut schema = json!({
            "title": "Root",
            "definitions": {
                "D": {
                    "title": "Kept",
                    "anyOf": [{
                        "title": "Variant",
                        "properties": { "a": { "$ref": "#/$defs/X", "format": "uri" } },
                        "additionalProperties": false
                    }],
                    "items": { "title": "Dropped" },
                    "properties": {
                        "title": { "type": "string", "title": "Dropped" },
                        "c": { "$id": "x", "$ref": "../context/context.schema.json" }
                    },
                    "enum": [{ "title": "data" }]
                }
            }
        });
        rewrite(&mut schema).unwrap();
        let expected = json!({
            "title": "Root",
            "definitions": {
                "D": {
                    "title": "Kept",
                    "oneOf": [{
                        "title": "Variant",
                        "properties": { "a": { "$ref": "#/definitions/X" } },
                        "additionalProperties": false
                    }],
                    "items": {},
                    "properties": {
                        "title": { "type": "string" },
                        "c": { "$ref": "#/definitions/Context" }
                    },
                    "enum": [{ "title": "data" }]
                }
            }
        });
        assert_eq!(schema, expected);
    }

    #[test]
    fn an_any_of_with_an_open_option_fails() {
        let mut schema = json!({ "anyOf": [{ "type": "object" }] });
        assert!(rewrite(&mut schema).is_err());
    }
}
