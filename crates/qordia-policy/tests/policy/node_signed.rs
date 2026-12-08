//! Desks signed by `qordia manifest sign`, the Node command, with a key it made and then lost: one
//! signature whose S is in the lower half of the curve's order, and one in the upper.

use serde_json::json;

use crate::support::{machine, url};

const MANIFEST: &[u8] = include_bytes!("../fixtures/node-signed/qordia.json");
const SIGNATURES: [(&str, &[u8]); 2] = [
    (
        "low-s.jws",
        include_bytes!("../fixtures/node-signed/low-s.jws"),
    ),
    (
        "high-s.jws",
        include_bytes!("../fixtures/node-signed/high-s.jws"),
    ),
];

#[test]
#[cfg_attr(miri, ignore = "elliptic-curve arithmetic is too slow under miri")]
fn desks_the_qordia_command_signs_open_only_as_signed() {
    let key = include_str!("../fixtures/node-signed/key.jwk").trim();
    let policies = machine(json!({
        "RequireSignedManifest": true,
        "ManifestSigningKeys": [key],
    }));
    let desk = url("https://desks.acme.example/trading/qordia.json");
    let elsewhere = url("https://desks.acme.example/sales/qordia.json");
    let mut changed = MANIFEST.to_vec();
    changed[0] ^= 1;
    for (name, jws) in SIGNATURES {
        let check = |at, manifest| policies.check_manifest(at, manifest, Some(jws));
        assert!(check(&desk, MANIFEST).is_ok(), "{name}");
        assert!(check(&desk, &changed).is_err(), "{name}");
        assert!(check(&elsewhere, MANIFEST).is_err(), "{name}");
    }
}
