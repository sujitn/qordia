//! The signature of a token. `qordia-auth` checks what it says.

use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use qordia_auth::{Claims, TokenError};

/// The algorithms a provider may sign with. All use a key pair, so nobody can sign with what the
/// provider publishes.
const ALLOWED: [Algorithm; 3] = [Algorithm::RS256, Algorithm::PS256, Algorithm::ES256];

/// The claims of `token`, if one of the provider's `keys`, a JWKS document, signed it.
///
/// # Errors
///
/// [`TokenError`] for any other token.
pub fn verify(token: &str, keys: &[u8]) -> Result<Claims, TokenError> {
    let invalid = |why: String| TokenError(format!("the token cannot be trusted: {why}"));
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
    use qordia_auth::Missing;
    use serde::Deserialize;
    use serde_json::{Value, json};
    use std::collections::{BTreeMap, BTreeSet};

    /// Keys of a provider and tokens it signed, in their three parts, made with Node.js. Nobody
    /// has the private keys.
    #[derive(Deserialize)]
    struct Signed {
        keys: Value,
        tokens: BTreeMap<String, [String; 3]>,
        only: Only,
        roles: Roles,
    }

    /// A key, and tokens it signed with groups, and with them elsewhere.
    #[derive(Deserialize)]
    struct Roles {
        key: Value,
        groups: [String; 3],
        elsewhere: [String; 3],
    }

    /// A provider's only key, and a token that does not name it.
    #[derive(Deserialize)]
    struct Only {
        key: Value,
        token: [String; 3],
    }

    fn read() -> Signed {
        serde_json::from_str(include_str!("../tests/fixtures/id-tokens.json")).unwrap()
    }

    fn signed() -> (Vec<u8>, BTreeMap<String, [String; 3]>) {
        let Signed { keys, tokens, .. } = read();
        let keys = json!({ "keys": keys });
        (keys.to_string().into_bytes(), tokens)
    }

    #[test]
    fn a_token_need_not_name_the_providers_only_key() {
        let Only { key, token } = read().only;
        let keys = json!({ "keys": [key] }).to_string();
        verify(&token.join("."), keys.as_bytes()).unwrap();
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

    /// The claims that grant roles survive the signature check, as the desk reads them.
    #[test]
    fn a_signed_token_keeps_the_claims_that_grant_roles() {
        let Roles {
            key,
            groups,
            elsewhere,
        } = read().roles;
        let keys = json!({ "keys": [key] }).to_string();
        let trader = BTreeSet::from(["g1".to_owned()]);
        let roles = qordia_manifest::Roles {
            claim: "groups".to_owned(),
            grants: BTreeMap::from([("trader".to_owned(), trader.clone())]),
        };
        let granted = |token: [String; 3]| {
            let claims = verify(&token.join("."), keys.as_bytes()).unwrap();
            claims.granted(&roles)
        };
        assert_eq!(granted(groups), Ok(BTreeSet::from(["trader".to_owned()])));
        assert_eq!(granted(elsewhere), Err(Missing::Elsewhere));
    }
}
