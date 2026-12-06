//! The intents an app or module handles, which the desktop agent matches raised intents against.

use std::collections::BTreeMap;

use qordia_core::Limit;
use qordia_types::manifest_v1::IntentHandler;

use crate::check::{fdc3_name, within};
use crate::error::Issues;

const INTENT_FIX: &str = "name it as apps raise it, such as `ViewChart`";
const CONTEXT_FIX: &str = "name a context type, such as `fdc3.instrument`";
const RESULT_FIX: &str = "name the result type, such as `fdc3.order` or `channel<fdc3.order>`";

/// The intents `handled` lists, by name, if each passes and there are at most `limit` of them.
/// `path` names the field that lists them.
pub fn check_intents(
    handled: &BTreeMap<String, IntentHandler>,
    limit: Limit,
    path: &str,
    issues: &mut Issues,
) -> BTreeMap<String, IntentHandler> {
    let fix = format!("handle at most {} intents", limit.max());
    if !within(path, handled.len(), limit, &fix, issues) {
        return BTreeMap::new();
    }
    for (name, handler) in handled {
        // The name as a JSON string, quoted and escaped.
        let at = format!("{path}[{}]", serde_json::Value::from(name.as_str()));
        fdc3_name(name, &at, INTENT_FIX, issues);
        check_contexts(&handler.contexts, &format!("{at}.contexts"), issues);
        if let Some(result_type) = &handler.result_type {
            fdc3_name(result_type, &format!("{at}.resultType"), RESULT_FIX, issues);
        }
    }
    handled.clone()
}

/// Checks that the `contexts` field at `path` lists at most the cap of context types, each by a
/// name an app could send.
pub fn check_contexts(contexts: &[String], path: &str, issues: &mut Issues) {
    let limit = Limit::ContextTypesPerIntent;
    let fix = format!("accept at most {} context types", limit.max());
    if !within(path, contexts.len(), limit, &fix, issues) {
        return;
    }
    for (j, context) in contexts.iter().enumerate() {
        fdc3_name(context, &format!("{path}[{j}]"), CONTEXT_FIX, issues);
    }
}
