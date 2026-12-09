//! Any JSON as both levels of policy, then decisions with it: never a panic, a hang or memory
//! that runs away.
#![no_main]

use libfuzzer_sys::fuzz_target;
use qordia_policy::{Policies, Read};

fuzz_target!(|data: &[u8]| {
    let Ok(policy) = serde_json::from_slice::<serde_json::Value>(data) else {
        return;
    };
    let read = Read {
        machine: Some(policy.clone()),
        user: Some(policy),
    };
    let (Ok(policies), Ok(desk)) = (
        Policies::parse(&read),
        url::Url::parse("https://desks.acme.example/trading/qordia.json"),
    ) else {
        return;
    };
    // Allowing or refusing are both fine; only a crash is a finding.
    let _outcomes = (
        policies.may_open(&desk),
        policies.wants_signature(&desk),
        policies.check_manifest(&desk, b"{}", None),
        policies.check_state_service(&desk),
        policies.dev(true),
        policies.is_managed(),
    );
});
