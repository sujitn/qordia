//! Any bytes as a saved workspace: reading one must never panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use qordia_workspace::{decode, open};

fuzz_target!(|data: &[u8]| {
    // Accepting or rejecting are both fine; only a crash is a finding.
    let _workspace = decode(data).map(|document| open(document.value));
});
