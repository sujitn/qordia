//! What an app's scopes let it have.

use qordia_auth::{AuthError, check_scopes};
use qordia_core::{Classify, ErrorCode};
use serde_json::json;

use crate::support::{desk, desk_with};

#[test]
fn an_app_gets_only_the_scopes_it_declares() {
    let blotter = desk(&json!({})).app;
    let check = |asked: &[&str]| {
        let asked: Vec<String> = asked.iter().map(ToString::to_string).collect();
        check_scopes(&blotter, &asked)
    };
    assert_eq!(check(&["trades", "openid"]), check(&["trades"]));
    let denied = check(&["trades", "admin"]).unwrap_err();
    assert_eq!(denied.code(), ErrorCode::PermissionDenied);
    let expected = "app `blotter` needs the `admin` scope in the desk's manifest";
    assert_eq!(denied.to_string(), expected);
    assert_eq!(check(&[]).unwrap_err(), AuthError::NoScopes);
    assert_eq!(check(&["a b"]).unwrap_err().code(), ErrorCode::InvalidInput);
}

#[test]
fn an_app_learns_of_the_user_what_its_scopes_cover() {
    let seen = |scopes: &[&str]| {
        let mut desk = desk_with(&json!({}), scopes);
        desk.sign_in("alice", "r1");
        let user = desk.broker.user(&desk.app)?;
        assert_eq!(user.id, "alice");
        Ok((user.name, user.email))
    };
    let (name, email) = ("Alice".to_owned(), "alice@acme.example".to_owned());
    assert_eq!(seen(&["openid"]), Ok((None, None)));
    assert_eq!(seen(&["openid", "profile"]), Ok((Some(name), None)));
    assert_eq!(seen(&["openid", "email"]), Ok((None, Some(email))));
    let denied: AuthError = seen(&["profile"]).unwrap_err();
    assert_eq!(denied.code(), ErrorCode::PermissionDenied);
}
