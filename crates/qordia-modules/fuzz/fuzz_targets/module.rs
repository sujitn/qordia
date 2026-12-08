//! Any bytes into `qordia_modules::parse`: it must never panic, hang or run away with memory.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(location) = url::Url::parse("file:///desk/node_modules/m/qordia-module.json") else {
        return;
    };
    // Accepting or rejecting are both fine; only a crash is a finding.
    let _outcome = qordia_modules::parse(data, &location);
});
