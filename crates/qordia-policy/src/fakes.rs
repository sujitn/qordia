//! A fake of the port, and a signer of desks, for tests in any crate.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::json;

use crate::jws::{PLACE, signing_input};
use crate::{PolicyError, PolicySource, Read};

/// A policy source that answers with what it was given.
#[derive(Clone, Debug)]
pub struct FakeSource(pub Result<Read, PolicyError>);

impl PolicySource for FakeSource {
    fn read(&self) -> Result<Read, PolicyError> {
        self.0.clone()
    }
}

/// Signs desks as `qordia manifest sign` does.
pub struct Signer {
    kid: String,
    key: SigningKey,
}

impl Signer {
    /// A signer whose private key is the byte `seed` 32 times, so that tests can make several:
    /// `None` for 0 and 255, which are not keys.
    #[must_use]
    pub fn new(kid: &str, seed: u8) -> Option<Self> {
        let key = SigningKey::from_slice(&[seed; 32]).ok()?;
        let kid = kid.to_owned();
        Some(Self { kid, key })
    }

    /// Its public key, as an entry of `ManifestSigningKeys` holds it.
    #[must_use]
    pub fn public_key(&self) -> String {
        let point = self.key.verifying_key().to_sec1_point(false);
        let coordinate = |range| {
            point
                .as_bytes()
                .get(range)
                .map(|c| URL_SAFE_NO_PAD.encode(c))
        };
        let jwk = json!({
            "kty": "EC",
            "crv": "P-256",
            "kid": self.kid,
            "x": coordinate(1..33),
            "y": coordinate(33..65),
        });
        jwk.to_string()
    }

    /// The `.jws` of the manifest `bytes`, for a desk that may load from `place`.
    #[must_use]
    pub fn sign(&self, bytes: &[u8], place: &str) -> Vec<u8> {
        let header = json!({ "alg": "ES256", "kid": self.kid, PLACE: place, "crit": [PLACE] });
        let header = URL_SAFE_NO_PAD.encode(header.to_string());
        let signature: Signature = self.key.sign(&signing_input(&header, bytes));
        let signature = URL_SAFE_NO_PAD.encode(signature.to_bytes());
        format!("{header}..{signature}\n").into_bytes()
    }
}
