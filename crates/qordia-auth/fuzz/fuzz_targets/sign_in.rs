//! Any bytes as a discovery document or a redirect: reading them must never panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use qordia_auth::{Provider, desk_of};
use url::Url;

fuzz_target!(|data: &[u8]| {
    // Accepting or rejecting are both fine; only a crash is a finding.
    let _provider = Provider::parse(data, "https://login.acme.example");
    let redirect = core::str::from_utf8(data).ok();
    let _desk = redirect
        .and_then(|url| Url::parse(url).ok())
        .map(|url| desk_of(&url));
});
