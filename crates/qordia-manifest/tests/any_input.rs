//! `parse` on any input: it never panics, and every rejection says where and how to fix it.
#![cfg(test)]

use proptest::prelude::*;
use qordia_core::Limit;
use qordia_manifest::parse;
use url::Url;

fn local() -> Url {
    Url::parse("file:///C:/desk/qordia.json").unwrap()
}

/// JSON values built from the manifest's own vocabulary, so most cases get past the syntax
/// check and exercise the structural and semantic checks.
fn json() -> impl Strategy<Value = String> {
    let words = prop_oneof![
        Just("platform"),
        Just("apps"),
        Just("id"),
        Just("name"),
        Just("appId"),
        Just("title"),
        Just("type"),
        Just("web"),
        Just("details"),
        Just("url"),
        Just("window"),
        Just("width"),
        Just("workspaces"),
        Just("permissions"),
        Just("apps.launch"),
        Just("../x"),
        Just("startWorkspace"),
        Just("interop"),
        Just("intents"),
        Just("listensFor"),
        Just("contexts"),
    ];
    let leaf = prop_oneof![
        words.clone().prop_map(|w| format!("\"{w}\"")),
        any::<i64>().prop_map(|n| n.to_string()),
        Just("true".to_owned()),
        Just("null".to_owned()),
    ];
    leaf.prop_recursive(4, 48, 6, move |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..6)
                .prop_map(|items| format!("[{}]", items.join(","))),
            proptest::collection::vec((words.clone(), inner), 0..6).prop_map(|fields| {
                let fields: Vec<String> =
                    fields.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
                format!("{{{}}}", fields.join(","))
            }),
        ]
    })
}

proptest! {
    /// Parsing never panics, and a rejection always says where and how to fix it.
    #[test]
    fn parse_never_panics(text in prop_oneof![json(), any::<String>()]) {
        if let Err(error) = parse(text.as_bytes(), &local()) {
            prop_assert!(!error.issues().is_empty() && error.issues().len() <= Limit::ManifestIssues.max());
            prop_assert!(error.issues().iter().all(|i| !i.path.is_empty() && !i.fix.is_empty()));
        }
    }
}
