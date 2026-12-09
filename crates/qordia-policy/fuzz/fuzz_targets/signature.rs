//! Any bytes as a desk's `.jws`, checked against a policy that trusts one key: never a panic, a
//! hang or memory that runs away.
#![no_main]

use libfuzzer_sys::fuzz_target;
use qordia_policy::{Policies, Read};
use serde_json::json;

/// The public key of RFC 7515, appendix A.3.
const KEY: &str = r#"{"kty":"EC","crv":"P-256","kid":"rfc","x":"f83OJ3D2xF1Bg8vub9tLe1gHMzV76e8Tus9uPHvRVEU","y":"x_FEzRu9m36HLN_tue659LNpXW6pCyStikYjKIWI5a0"}"#;

fuzz_target!(|data: &[u8]| {
    let read = Read {
        machine: Some(json!({ "AllowedManifestUrls": [], "ManifestSigningKeys": [KEY] })),
        user: None,
    };
    let (Ok(policies), Ok(desk)) = (
        Policies::parse(&read),
        url::Url::parse("https://desks.acme.example/qordia.json"),
    ) else {
        return;
    };
    // Opening or refusing are both fine; only a crash is a finding.
    let _outcome = policies.check_manifest(&desk, b"{}", Some(data));
});
