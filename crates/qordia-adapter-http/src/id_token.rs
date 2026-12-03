//! The signature of an ID token. `qordia-auth` checks what it says.

use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use qordia_auth::{Claims, IdpError};

/// The algorithms a provider may sign with. All use a key pair, so nobody can sign with what the
/// provider publishes.
const ALLOWED: [Algorithm; 3] = [Algorithm::RS256, Algorithm::PS256, Algorithm::ES256];

/// The claims of `token`, if one of the provider's `keys`, a JWKS document, signed it.
pub(crate) fn verify(token: &str, keys: &[u8]) -> Result<Claims, IdpError> {
    let invalid = |why: String| IdpError::Invalid(format!("the ID token cannot be trusted: {why}"));
    let header = decode_header(token).map_err(|error| invalid(error.to_string()))?;
    if !ALLOWED.contains(&header.alg) {
        return Err(invalid(format!("it is signed with {:?}", header.alg)));
    }
    let JwkSet { keys } = serde_json::from_slice(keys).map_err(|e| invalid(e.to_string()))?;
    let mut keys = keys.iter();
    // A provider with one key need not name it.
    let key = keys.find(|key| header.kid.is_none() || key.common.key_id == header.kid);
    let key = key.ok_or_else(|| invalid("the provider has no such key".to_owned()))?;
    let key = DecodingKey::from_jwk(key).map_err(|error| invalid(error.to_string()))?;
    let mut signature_only = Validation::new(header.alg);
    signature_only.required_spec_claims.clear();
    signature_only.validate_exp = false;
    signature_only.validate_aud = false;
    let read = decode::<Claims>(token, &key, &signature_only);
    Ok(read.map_err(|error| invalid(error.to_string()))?.claims)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    /// Keys of a provider and tokens it signed, in their three parts, made with Node.js. Nobody
    /// has the private keys.
    #[derive(Deserialize)]
    struct Signed {
        keys: Vec<Value>,
        tokens: BTreeMap<String, [String; 3]>,
    }

    fn signed() -> (Vec<u8>, BTreeMap<String, [String; 3]>) {
        let signed = include_str!("../tests/fixtures/id-tokens.json");
        let Signed { mut keys, tokens } = serde_json::from_str(signed).unwrap();
        // Providers publish keys of kinds nobody here knows.
        keys.push(json!({ "kty": "new", "kid": "n" }));
        keys.push(json!({ "kty": "EC", "crv": "new", "kid": "c", "x": "AA", "y": "AA" }));
        let keys = json!({ "keys": keys });
        (keys.to_string().into_bytes(), tokens)
    }

    #[test]
    fn a_token_must_be_whole_and_signed_by_the_provider() {
        let (keys, tokens) = signed();
        for algorithm in ["RS256", "PS256", "ES256"] {
            let [header, claims, signature] = &tokens[algorithm];
            verify(&format!("{header}.{claims}.{signature}"), &keys).unwrap();
            let other = &tokens["RS512"][2];
            for token in [
                format!("{header}.{header}.{signature}"),
                format!("{header}.{claims}.{other}"),
                format!("{header}.{claims}."),
            ] {
                assert!(verify(&token, &keys).is_err(), "{algorithm}");
            }
            assert!(verify(&format!("{header}.{claims}.{signature}"), b"{}").is_err());
        }
    }

    #[test]
    fn other_algorithms_are_refused() {
        let (keys, tokens) = signed();
        let refused = verify(&tokens["RS512"].join("."), &keys).unwrap_err();
        assert!(refused.to_string().ends_with("it is signed with RS512"));
        let claims = &tokens["RS256"][1];
        // `{"alg":"none"}` and `{"alg":"HS256","kid":"rsa"}`.
        for header in [
            "eyJhbGciOiJub25lIn0",
            "eyJhbGciOiJIUzI1NiIsImtpZCI6InJzYSJ9",
        ] {
            assert!(verify(&format!("{header}.{claims}."), &keys).is_err());
        }
    }
}
