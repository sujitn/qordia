//! The FDC3 message schemas in `schemas/ipc/fdc3/`, copied verbatim from FINOS, as one schema
//! typify can read. Every file's definitions move into one `definitions` map. Each
//! message becomes one object made from its base and its own fields, inside the union of its
//! base: `AppRequest`, `AgentResponse` or `AgentEvent`. The unions are tagged by `type`, so a
//! message is read by its tag, not by trying every variant. Contexts, and what apps say about them
//! in their metadata, become `serde_json::Value`, so the agent passes them on untouched.

mod copies;
mod refs;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::failure::{Context, Failure, Result};
use crate::repo;

pub(crate) use copies::drift;
pub(crate) use refs::{MAX_NODES, reference};

/// Where the copies live, repo-relative.
pub(crate) const DIR: &str = "schemas/ipc/fdc3";

/// The generated Rust module.
pub(crate) const MODULE: &str = "fdc3";

/// Each message base, and the union its messages form.
const UNIONS: [(&str, &str); 3] = [
    ("appRequest.schema.json", "AppRequest"),
    ("agentResponse.schema.json", "AgentResponse"),
    ("agentEvent.schema.json", "AgentEvent"),
];

const SUFFIX: &str = ".schema.json";

/// The bundled schema, from the copies among `files` (repo-relative paths).
pub(crate) fn bundle(root: &Path, files: &[String]) -> Result<Value> {
    let mut docs = load(root, files)?;
    let mut definitions = Map::new();
    for (file, doc) in &docs {
        for section in ["$defs", "definitions"] {
            for (name, schema) in doc
                .get(section)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                insert_new(&mut definitions, name, schema.clone()).context(file)?;
            }
        }
    }
    share_base_fields(&mut docs, &mut definitions)?;
    let mut unions: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for (file, doc) in &docs {
        let Some(parts) = message_parts(doc, &docs) else {
            continue;
        };
        let (tag_definition, mut message) = merge(file, doc, &parts)?;
        // The tag is now inline, so its definition would only generate an unused type.
        definitions.remove(&tag_definition);
        name_fields(file, &mut message, &mut definitions)?;
        unions.entry(parts.union).or_default().push(message);
    }
    open_metadata(&mut definitions)?;
    insert_new(&mut definitions, "Context", untouched("Context"))?;
    for (union, messages) in unions {
        insert_new(
            &mut definitions,
            union,
            json!({ "title": union, "oneOf": messages }),
        )?;
    }
    let mut schema = Value::Object(Map::from_iter([
        (
            "$schema".to_owned(),
            json!("http://json-schema.org/draft-07/schema#"),
        ),
        ("definitions".to_owned(), Value::Object(definitions)),
    ]));
    refs::rewrite(&mut schema)?;
    Ok(schema)
}

/// The message schemas among `files`, by file name.
fn load(root: &Path, files: &[String]) -> Result<BTreeMap<String, Value>> {
    let prefix = format!("{DIR}/api/");
    let mut docs = BTreeMap::new();
    for path in files {
        let Some(name) = path.strip_prefix(&prefix).filter(|n| n.ends_with(SUFFIX)) else {
            continue;
        };
        let doc = serde_json::from_str(&repo::read(root, path)?)
            .context(format!("{path} is not JSON"))?;
        docs.insert(name.to_owned(), doc);
    }
    Ok(docs)
}

/// Adds a definition. Two files defining one name differently would make one of them wrong.
fn insert_new(into: &mut Map<String, Value>, name: &str, schema: Value) -> Result {
    match into.get(name) {
        Some(existing) if *existing != schema => Err(Failure::new(format!(
            "`{name}` is defined twice, differently"
        ))),
        Some(_) => Ok(()),
        None => {
            into.insert(name.to_owned(), schema);
            Ok(())
        }
    }
}

/// Makes what an app says about a context any JSON value, as the context is: the metadata in its
/// request, and the parts of it that `ContextMetadata` takes over.
fn open_metadata(definitions: &mut Map<String, Value>) -> Result {
    for name in [
        "AntiReplay",
        "AppProvidableContextMetadata",
        "DetachedSignature",
    ] {
        definitions.insert(name.to_owned(), untouched(name));
    }
    let custom = definitions
        .get_mut("ContextMetadata")
        .and_then(|metadata| metadata.pointer_mut("/properties/custom"))
        .ok_or_else(|| Failure::new("`ContextMetadata` has no `custom`"))?;
    *custom = json!({});
    Ok(())
}

/// The schema of any JSON value, named `title`.
fn untouched(title: &str) -> Value {
    json!({ "title": title, "description": "As the app sent it, passed on untouched." })
}

/// Moves each base field other than `type` into a definition `<Union><Field>`, so the messages
/// of a union, which take their base's fields, share one type for each (`AppRequestMeta`).
fn share_base_fields(
    docs: &mut BTreeMap<String, Value>,
    definitions: &mut Map<String, Value>,
) -> Result {
    for (file, union) in UNIONS {
        let fields = docs
            .get_mut(file)
            .and_then(|base| base.get_mut("properties"))
            .and_then(Value::as_object_mut)
            .ok_or_else(|| Failure::new(format!("{DIR}/api/{file} has no properties")))?;
        for (key, schema) in fields.iter_mut().filter(|(key, _)| *key != "type") {
            let name = format!("{union}{}", refs::type_name(key));
            let shared = std::mem::replace(schema, refs::reference(&name));
            insert_new(definitions, &name, shared)?;
        }
    }
    Ok(())
}

/// A message: the union it belongs to, its base, and its own fields.
struct Parts<'a> {
    union: &'static str,
    base: &'a Value,
    own: &'a Value,
}

/// A message's `allOf` lists a reference to its base, then its own fields.
fn message_parts<'a>(doc: &'a Value, docs: &'a BTreeMap<String, Value>) -> Option<Parts<'a>> {
    let [base, own] = doc.get("allOf")?.as_array()?.as_slice() else {
        return None;
    };
    let target = base.get("$ref")?.as_str()?;
    let (file, union) = UNIONS.into_iter().find(|(file, _)| *file == target)?;
    Some(Parts {
        union,
        base: docs.get(file)?,
        own,
    })
}

/// One object from a message's base and its own fields. A field given as `true` keeps the
/// base's schema, and `type` becomes the one-value enum typify reads as the union's tag.
/// Returns the definition of `type` the object replaces, with the object.
fn merge(file: &str, doc: &Value, parts: &Parts<'_>) -> Result<(String, Value)> {
    let missing = |what: &str| Failure::new(format!("{file}: no {what}"));
    let fields = |schema: &Value| schema.get("properties").and_then(Value::as_object).cloned();
    let mut properties = fields(parts.base).ok_or_else(|| missing("base properties"))?;
    for (key, schema) in fields(parts.own).ok_or_else(|| missing("own properties"))? {
        if schema != Value::Bool(true) {
            properties.insert(key, schema);
        }
    }
    let tag_definition = properties
        .get("type")
        .and_then(|schema| schema.get("$ref")?.as_str()?.strip_prefix("#/$defs/"))
        .map(str::to_owned)
        .ok_or_else(|| missing("`type` defined in `$defs`"))?;
    let tag = doc
        .pointer(&format!("/$defs/{tag_definition}/const"))
        .cloned()
        .ok_or_else(|| missing("constant `type`"))?;
    properties.insert(
        "type".to_owned(),
        json!({ "type": "string", "enum": [tag] }),
    );
    let required: BTreeSet<&str> = [parts.base, parts.own]
        .iter()
        .filter_map(|schema| schema.get("required")?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let description = doc.get("description").map(|d| ("description", d.clone()));
    let message = [
        ("type", json!("object")),
        ("properties", Value::Object(properties)),
        ("required", json!(required)),
        ("additionalProperties", json!(false)),
    ]
    .into_iter()
    .chain(description)
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    Ok((tag_definition, Value::Object(message)))
}

/// Moves each field schema a message writes inline into a definition `<Message><Field>`.
/// typify would name every one after the union (`AgentResponsePayload`) and keep only one.
fn name_fields(file: &str, message: &mut Value, definitions: &mut Map<String, Value>) -> Result {
    let title = refs::type_name(file);
    let properties = message
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flatten();
    for (key, schema) in properties {
        if key != "type" && schema.get("$ref").is_none() {
            let name = format!("{title}{}", refs::type_name(key));
            let inline = std::mem::replace(schema, refs::reference(&name));
            insert_new(definitions, &name, inline)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs(base: Value) -> BTreeMap<String, Value> {
        BTreeMap::from([("appRequest.schema.json".to_owned(), base)])
    }

    #[test]
    fn a_message_merges_its_base_and_its_own_fields() {
        let docs = docs(json!({
            "properties": { "type": { "type": "string" }, "payload": {}, "meta": { "title": "M" } },
            "required": ["type", "payload", "meta"]
        }));
        let doc = json!({
            "description": "D",
            "allOf": [
                { "$ref": "appRequest.schema.json" },
                { "properties": { "type": { "$ref": "#/$defs/T" }, "payload": { "title": "P" }, "meta": true } }
            ],
            "$defs": { "T": { "const": "xRequest" } }
        });
        let parts = message_parts(&doc, &docs).unwrap();
        assert_eq!(parts.union, "AppRequest");
        let (tag_definition, merged) = merge("xRequest.schema.json", &doc, &parts).unwrap();
        assert_eq!(tag_definition, "T");
        assert_eq!(merged["description"], "D");
        assert_eq!(merged["properties"]["type"]["enum"], json!(["xRequest"]));
        assert_eq!(merged["properties"]["payload"]["title"], "P");
        assert_eq!(merged["properties"]["meta"]["title"], "M");
        assert_eq!(merged["required"], json!(["meta", "payload", "type"]));
    }

    #[test]
    fn fields_written_inline_become_definitions_named_after_the_message() {
        let mut message = json!({ "properties": {
            "type": { "enum": ["xResponse"] },
            "meta": { "$ref": "#/definitions/M" },
            "payload": { "oneOf": [] }
        } });
        let mut definitions = Map::new();
        name_fields("xResponse.schema.json", &mut message, &mut definitions).unwrap();
        assert_eq!(definitions["XResponsePayload"], json!({ "oneOf": [] }));
        let properties = &message["properties"];
        assert_eq!(properties["payload"], refs::reference("XResponsePayload"));
        assert_eq!(properties["meta"], json!({ "$ref": "#/definitions/M" }));
        assert_eq!(properties["type"], json!({ "enum": ["xResponse"] }));
    }

    #[test]
    fn base_fields_become_shared_definitions() {
        let mut docs: BTreeMap<String, Value> = UNIONS
            .iter()
            .map(|(file, _)| ((*file).to_owned(), json!({ "properties": {} })))
            .collect();
        docs.insert(
            "agentEvent.schema.json".to_owned(),
            json!({ "properties": { "type": { "type": "string" }, "meta": { "title": "M" } } }),
        );
        let mut definitions = Map::new();
        share_base_fields(&mut docs, &mut definitions).unwrap();
        assert_eq!(definitions["AgentEventMeta"]["title"], "M");
        let fields = &docs["agentEvent.schema.json"]["properties"];
        assert_eq!(fields["meta"], refs::reference("AgentEventMeta"));
        assert_eq!(fields["type"], json!({ "type": "string" }));
    }

    #[test]
    fn what_apps_say_about_a_context_is_any_json() {
        let custom = json!({ "type": "object" });
        let metadata = json!({ "properties": { "custom": custom, "traceId": {} } });
        let mut definitions = Map::from_iter([
            ("AntiReplay".to_owned(), json!({ "type": "object" })),
            ("ContextMetadata".to_owned(), metadata),
        ]);
        open_metadata(&mut definitions).unwrap();
        assert_eq!(definitions["AntiReplay"], untouched("AntiReplay"));
        let custom = &definitions["ContextMetadata"]["properties"]["custom"];
        assert_eq!(*custom, json!({}));
        assert!(open_metadata(&mut Map::new()).is_err());
    }

    #[test]
    fn a_name_defined_twice_differently_fails() {
        let mut into = Map::new();
        insert_new(&mut into, "X", json!({ "type": "string" })).unwrap();
        insert_new(&mut into, "X", json!({ "type": "string" })).unwrap();
        assert!(insert_new(&mut into, "X", json!({ "type": "number" })).is_err());
    }
}
