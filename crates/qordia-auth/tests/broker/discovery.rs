//! Discovery documents, which come from the network.

use qordia_auth::{IdpError, Provider};
use serde_json::{Value, json};

use crate::support::changed;

const ISSUER: &str = "https://login.acme.example/v2";

fn discovered(change: &Value) -> Result<Provider, IdpError> {
    let document = json!({
        "issuer": ISSUER,
        "authorization_endpoint": "https://login.acme.example/authorize",
        "token_endpoint": "https://login.acme.example/token",
        "jwks_uri": "https://keys.acme.example/",
        "revocation_endpoint": "https://login.acme.example/revoke",
        "scopes_supported": ["openid"],
    });
    Provider::parse(changed(document, change).to_string().as_bytes(), ISSUER)
}

#[test]
fn a_discovery_document_must_be_the_issuers_own() {
    for issuer in [ISSUER, "https://login.acme.example/v2/"] {
        let document = "https://login.acme.example/v2/.well-known/openid-configuration";
        assert_eq!(Provider::document(issuer).unwrap().as_str(), document);
    }
    let found = discovered(&json!({})).unwrap();
    assert_eq!(found.token.as_str(), "https://login.acme.example/token");
    let other = discovered(&json!({ "issuer": "https://evil.example" })).unwrap_err();
    let problem = format!("its issuer is `https://evil.example`, not `{ISSUER}`");
    assert_eq!(other, IdpError::Invalid(problem));
}

#[test]
fn no_endpoint_may_open_anything_but_a_web_page() {
    let endpoints = [
        "authorization_endpoint",
        "token_endpoint",
        "jwks_uri",
        "userinfo_endpoint",
        "revocation_endpoint",
    ];
    for endpoint in endpoints {
        for url in ["file:///C:/Windows/calc.exe", "http://evil.example/", "x"] {
            let refused = discovered(&json!({ endpoint: url }));
            assert!(matches!(refused, Err(IdpError::Invalid(_))), "{endpoint}");
        }
    }
}

#[test]
fn a_refusal_says_whether_the_user_must_sign_in_again() {
    let refusal = |answer: &str| IdpError::refusal(answer.as_bytes());
    for error in ["invalid_grant", "interaction_required", "login_required"] {
        let answer = format!(r#"{{"error":"{error}","error_description":"No"}}"#);
        assert_eq!(refusal(&answer), Some(IdpError::Ended("No".to_owned())));
    }
    let scope = refusal(r#"{"error":"invalid_scope"}"#);
    assert_eq!(scope, Some(IdpError::Refused("invalid_scope".to_owned())));
    assert_eq!(refusal("<html>"), None);
}
