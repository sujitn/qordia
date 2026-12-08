//! What the tests share.

use qordia_modules::ModuleId;
use qordia_policy::{Policies, PolicyError, Read, Refusal};
use serde_json::Value;
use url::Url;

pub(crate) const MANIFEST: &[u8] = b"{\"platform\":{\"id\":\"fx\"}}";

pub(crate) fn levels(machine: Option<Value>, user: Option<Value>) -> Policies {
    Policies::parse(&Read { machine, user }).unwrap()
}

pub(crate) fn machine(policy: Value) -> Policies {
    levels(Some(policy), None)
}

pub(crate) fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

pub(crate) fn module(id: &str) -> ModuleId {
    ModuleId::parse(id).unwrap()
}

pub(crate) fn refusal(result: Result<(), PolicyError>) -> Refusal {
    match result {
        Err(PolicyError::Refused(refusal)) => refusal,
        other => panic!("not refused: {other:?}"),
    }
}
