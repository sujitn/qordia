//! The intents an app handles, which the desktop agent matches raised intents against.

use std::collections::BTreeMap;

use qordia_core::Limit;
use qordia_types::manifest_v1::{self as record, IntentHandler};

use crate::check::{fdc3_name, within};
use crate::error::Issues;

const INTENT_FIX: &str = "name it as apps raise it, such as `ViewChart`";
const CONTEXT_FIX: &str = "name a context type, such as `fdc3.instrument`";
const RESULT_FIX: &str = "name the result type, such as `fdc3.order` or `channel<fdc3.order>`";

/// The intents `record` handles, by name. `path` names its `listensFor` field.
pub(crate) fn check(
    record: &record::App,
    path: &str,
    issues: &mut Issues,
) -> BTreeMap<String, IntentHandler> {
    let Some(intents) = record.interop.as_ref().and_then(|i| i.intents.as_ref()) else {
        return BTreeMap::new();
    };
    let handled = &intents.listens_for;
    let limit = Limit::IntentsPerApp;
    let fix = format!("handle at most {} intents", limit.max());
    if !within(path, handled.len(), limit, &fix, issues) {
        return BTreeMap::new();
    }
    for (name, handler) in handled {
        // The name as a JSON string, quoted and escaped.
        let at = format!("{path}[{}]", serde_json::Value::from(name.as_str()));
        fdc3_name(name, &at, INTENT_FIX, issues);
        contexts(&handler.contexts, &format!("{at}.contexts"), issues);
        if let Some(result_type) = &handler.result_type {
            fdc3_name(result_type, &format!("{at}.resultType"), RESULT_FIX, issues);
        }
    }
    handled.clone()
}

/// Checks that the intent whose `contexts` field is at `path` accepts at most the cap of
/// context types, each by a name an app could send.
fn contexts(contexts: &[String], path: &str, issues: &mut Issues) {
    let limit = Limit::ContextTypesPerIntent;
    let fix = format!("accept at most {} context types", limit.max());
    if !within(path, contexts.len(), limit, &fix, issues) {
        return;
    }
    for (j, context) in contexts.iter().enumerate() {
        fdc3_name(context, &format!("{path}[{j}]"), CONTEXT_FIX, issues);
    }
}
