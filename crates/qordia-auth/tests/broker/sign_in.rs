//! Signing in, unlocking and signing out.

use core::time::Duration;

use qordia_auth::fakes::FakeEntropy;
use qordia_auth::{
    AuthError, BrowserError, ExposeSecret, IdpAnswer, IdpError, IdpRequest, Input, NoEntropy,
    RefreshToken, Secrets, desk_of,
};
use qordia_core::Limit;
use qordia_types::session_v1::SessionState;
use serde_json::json;
use url::Url;

use crate::support::{
    NOW, authorization, desk, desk_with, field, kept, redeemed, redirected, refreshed, revoked,
};

#[test]
fn a_sign_in_goes_through_the_browser() {
    let mut desk = desk(&json!({}));
    let page = desk.at_the_provider();
    assert_eq!(field(&page, "tenant"), "acme");
    assert_eq!(field(&page, "scope"), "offline_access openid trades");
    assert_eq!(field(&page, "redirect_uri"), "http://localhost:1/callback");
    assert_eq!(field(&page, "code_challenge_method"), "S256");
    assert!(!page.as_str().contains("prompt"));
    desk.give(redirected(&field(&page, "state"), "code=c1"));
    let (id, request) = desk.sent();
    let IdpRequest::Redeem { code, verifier, .. } = request else {
        panic!("{request:?}");
    };
    assert_eq!(code.expose_secret(), "c1");
    assert_eq!(verifier.expose_secret().len(), 43);
    assert_eq!(desk.broker.state(), SessionState::SignedOut);
    desk.report(id, Ok(redeemed(desk.claims(&page, &json!({})), "r1")));
    assert_eq!(desk.broker.state(), SessionState::Active);
    let stored = kept(&desk.actions).remove(0).unwrap();
    assert!(stored.expose_secret().contains("r1"));
    assert_eq!(desk.replies(), [(0, Ok(None))]);
}

#[test]
fn a_link_names_its_desk() {
    let page = desk(&json!({})).at_the_provider();
    let state = field(&page, "state");
    let link = Url::parse(&format!("qordia://auth?code=x&state={state}")).unwrap();
    assert_eq!(desk_of(&link).as_deref(), Some("acme"));
    let long = "a".repeat(Limit::DeskIdLength.max() + 1);
    for stray in ["acme", ".x", "../acme.x", "Acme.x", &format!("{long}.x")] {
        let link = Url::parse(&format!("qordia://auth?state={stray}")).unwrap();
        assert_eq!(desk_of(&link), None, "{stray}");
    }
}

#[test]
fn only_the_redirect_of_this_sign_in_counts_and_once() {
    let mut desk = desk(&json!({}));
    let page = desk.at_the_provider();
    let state = field(&page, "state");
    for stray in ["acme.guess", "", "acme"] {
        desk.give(redirected(stray, "code=theirs"));
        assert!(desk.take().is_empty(), "{stray}");
    }
    let id = desk.come_back(&page);
    desk.give(redirected(&state, "code=again"));
    assert!(desk.take().is_empty());
    desk.report(id, Ok(redeemed(desk.claims(&page, &json!({})), "r1")));
    desk.take();
    desk.give(redirected(&state, "code=later"));
    assert!(desk.take().is_empty());
}

#[test]
fn every_bad_id_token_is_refused_and_its_session_revoked() {
    let seconds = NOW.as_millis() / 1000;
    for (change, what) in [
        (json!({ "iss": "https://evil.example" }), "issuer"),
        (json!({ "aud": "other" }), "audience"),
        (json!({ "aud": ["desk", "other"] }), "audience"),
        (json!({ "azp": "other" }), "authorized party"),
        (json!({ "nonce": "replayed" }), "nonce"),
        (json!({ "exp": seconds - 60 }), "expiry"),
        (json!({ "iat": seconds + 61 }), "issue time"),
        (json!({ "auth_time": seconds - 61 }), "sign-in time"),
        // Anyone at the desk can take `prompt` and `max_age` out of the address.
        (json!({ "auth_time": null }), "sign-in time"),
    ] {
        let mut desk = desk(&json!({ "maxMinutes": 60 }));
        let page = desk.at_the_provider();
        assert_eq!(field(&page, "prompt"), "login");
        assert_eq!(field(&page, "max_age"), "600");
        let id = desk.come_back(&page);
        desk.report(id, Ok(redeemed(desk.claims(&page, &change), "r1")));
        assert_eq!(revoked(&desk.actions), ["r1"], "{what}");
        let problem = IdpError::Invalid(format!("the ID token has the wrong {what}"));
        assert_eq!(desk.replies(), [(0, Err(problem.into()))]);
        assert_eq!(desk.broker.state(), SessionState::SignedOut);
    }
}

#[test]
fn a_session_with_an_unsigned_id_token_is_revoked() {
    let mut desk = desk(&json!({}));
    let page = desk.at_the_provider();
    let id = desk.come_back(&page);
    let forged = IdpError::Invalid("no such key".to_owned());
    let answer = IdpAnswer::Redeemed {
        claims: Err(forged.clone()),
        refresh: Some(RefreshToken::new("r1".to_owned())),
    };
    desk.report(id, Ok(answer));
    assert_eq!(revoked(&desk.actions), ["r1"]);
    assert_eq!(desk.replies(), [(0, Err(forged.into()))]);
}

#[test]
fn a_good_id_token_may_name_several_audiences_and_a_recent_sign_in() {
    let mut desk = desk(&json!({ "maxMinutes": 60 }));
    let page = desk.at_the_provider();
    let id = desk.come_back(&page);
    let recent = NOW.as_millis() / 1000 - 60;
    let change = json!({ "aud": ["desk", "api"], "azp": "desk", "auth_time": recent });
    desk.report(id, Ok(redeemed(desk.claims(&page, &change), "r1")));
    assert_eq!(desk.replies(), [(0, Ok(None))]);
}

#[test]
fn a_name_may_come_from_the_user_info_of_the_same_user() {
    for (sub, expected) in [("alice", Some("Alice A")), ("bob", None)] {
        let mut desk = desk_with(&json!({}), &["openid", "profile"]);
        let page = desk.at_the_provider();
        let id = desk.come_back(&page);
        let mut claims = desk.claims(&page, &json!({ "name": null }));
        assert!(claims.lack_name());
        claims.complete(
            json!({ "sub": sub, "name": "Alice A" })
                .to_string()
                .as_bytes(),
        );
        desk.report(id, Ok(redeemed(claims, "r1")));
        let user = desk.broker.user(&desk.app).unwrap();
        assert_eq!(user.name.as_deref(), expected);
    }
}

#[test]
fn a_failed_sign_in_says_why_and_can_be_tried_again() {
    let mut desk = desk(&json!({}));
    let state = field(&desk.at_the_provider(), "state");
    desk.give(redirected(&state, "error=denied&error_description=No"));
    let no = IdpError::Refused("No".to_owned());
    assert_eq!(desk.replies(), [(0, Err(no.into()))]);

    desk.begin_sign_in(1);
    let (id, _) = desk.sent();
    let down = IdpError::Unreachable("offline".to_owned());
    desk.report(id, Err(down.clone()));
    assert_eq!(desk.replies(), [(1, Err(down.into()))]);

    let page = desk.at_the_provider();
    let id = desk.come_back(&page);
    let claims = Ok(Box::new(desk.claims(&page, &json!({}))));
    let refresh = None;
    desk.report(id, Ok(IdpAnswer::Redeemed { claims, refresh }));
    let none = IdpError::Invalid("it has no refresh token for the desk".to_owned());
    assert_eq!(desk.replies(), [(0, Err(none.into()))]);
    desk.sign_in("alice", "r1");
    assert_eq!(desk.broker.state(), SessionState::Active);
}

#[test]
fn a_sign_in_ends_when_given_up_replaced_or_too_slow() {
    let mut desk = desk(&json!({}));
    desk.begin_sign_in(0);
    desk.take();
    desk.begin_sign_in(1);
    assert_eq!(desk.replies(), [(0, Err(AuthError::Cancelled))]);
    let closed = BrowserError("no browser".to_owned());
    desk.give(Input::GiveUp(closed.clone().into()));
    assert_eq!(desk.replies(), [(1, Err(closed.into()))]);
    desk.begin_sign_in(2);
    desk.take();
    desk.pass(Duration::from_mins(10));
    assert_eq!(desk.replies(), [(2, Err(AuthError::TimedOut))]);
    // Nothing is left to end.
    desk.give(Input::GiveUp(AuthError::Cancelled));
    assert!(desk.take().is_empty());
}

#[test]
fn signing_in_twice_changes_nothing() {
    let mut desk = desk(&json!({}));
    desk.sign_in("alice", "r1");
    desk.take();
    desk.begin_sign_in(5);
    assert_eq!(desk.replies(), [(5, Ok(None))]);
}

#[test]
fn only_the_user_who_locked_the_desk_unlocks_it() {
    let mut desk = desk(&json!({ "idleMinutes": 5 }));
    desk.sign_in("alice", "r1");
    // It signs in at every start, so it keeps nothing.
    assert!(kept(&desk.take()).is_empty());
    desk.idle(Duration::from_mins(5));
    assert_eq!(desk.broker.state(), SessionState::Locked);
    assert_eq!(revoked(&desk.take()), ["r1"]);
    desk.sign_in("mallory", "r2");
    assert_eq!(revoked(&desk.actions), ["r2"]);
    assert_eq!(desk.replies(), [(0, Err(AuthError::SomeoneElse))]);
    assert_eq!(desk.broker.state(), SessionState::Locked);
    desk.sign_in("alice", "r3");
    assert_eq!(desk.broker.state(), SessionState::Active);
}

#[test]
fn idle_time_counts_from_the_sign_in() {
    let mut desk = desk(&json!({ "idleMinutes": 1 }));
    desk.sign_in("alice", "r1");
    // She approved it on her phone.
    desk.give(Input::Tick(Duration::from_mins(2)));
    assert_eq!(desk.broker.state(), SessionState::Active);
    desk.idle(Duration::from_mins(1));
    assert_eq!(desk.broker.state(), SessionState::Locked);
}

#[test]
fn signing_out_forgets_the_user() {
    let mut desk = desk(&json!({ "idleMinutes": 5 }));
    desk.sign_in("alice", "r1");
    desk.take();
    desk.give(Input::SignOut);
    assert!(matches!(kept(&desk.actions)[..], [None]));
    assert_eq!(revoked(&desk.actions), ["r1"]);
    assert_eq!(desk.broker.user(&desk.app), Err(AuthError::NotSignedIn));
    // Also from a locked desk, and while someone unlocks it. Anyone may sign in next.
    desk.sign_in("alice", "r2");
    desk.idle(Duration::from_mins(5));
    desk.begin_sign_in(1);
    assert_eq!(desk.broker.state(), SessionState::Locked);
    desk.give(Input::SignOut);
    assert_eq!(desk.broker.state(), SessionState::SignedOut);
    desk.take();
    desk.sign_in("bob", "r3");
    assert_eq!(desk.broker.user(&desk.app).unwrap().id, "bob");
    desk.idle(Duration::from_mins(5));
    desk.give(Input::SignOut);
    assert_eq!(desk.broker.state(), SessionState::SignedOut);
}

#[test]
fn an_earlier_session_goes_on_if_the_policy_lets_it() {
    let mut first = desk(&json!({}));
    first.sign_in("alice", "r1");
    let stored = kept(&first.actions).remove(0);
    let later = NOW.saturating_add(Duration::from_hours(100));

    let mut second = desk(&json!({}));
    second.now = later;
    second.give(Input::Start(stored.clone()));
    assert_eq!(second.broker.state(), SessionState::Active);
    let (id, token, _) = second.sent_refresh();
    assert_eq!(token, "r1");
    // It starts during an outage too.
    second.report(id, Err(IdpError::Unreachable("offline".to_owned())));
    assert_eq!(second.broker.user(&second.app).unwrap().id, "alice");

    for (policy, scope) in [
        (json!({ "maxMinutes": 60 }), "trades"),
        (json!({ "idleMinutes": 5 }), "trades"),
        // The provider never heard of this one.
        (json!({}), "orders"),
    ] {
        let mut strict = desk_with(&policy, &["openid", scope]);
        strict.now = later;
        strict.give(Input::Start(stored.clone()));
        assert_eq!(strict.broker.state(), SessionState::SignedOut);
        assert_eq!(revoked(&strict.actions), ["r1"]);
    }
}

#[test]
fn a_desk_starts_signed_out_without_a_readable_session() {
    let mut desk = desk(&json!({}));
    desk.give(Input::Start(None));
    assert!(desk.take().is_empty());
    desk.give(Input::Start(Some("{}".to_owned().into())));
    assert!(matches!(kept(&desk.take())[..], [None]));
    assert_eq!(desk.broker.state(), SessionState::SignedOut);
    // Starting is over once someone has signed in.
    desk.sign_in("alice", "r1");
    desk.take();
    desk.give(Input::Start(Some("{}".to_owned().into())));
    assert!(desk.take().is_empty());
}

#[test]
fn an_answer_to_another_request_fails_the_sign_in() {
    let mut desk = desk(&json!({}));
    desk.begin_sign_in(0);
    let (id, _) = desk.sent();
    desk.report(id, Ok(refreshed("a1", None)));
    assert!(matches!(desk.replies()[..], [(0, Err(_))]));
    desk.sign_in("alice", "r1");
    desk.take();
    desk.ask("trades", 1);
    let (id, _) = desk.sent();
    desk.report(id, Ok(IdpAnswer::Discovered(authorization())));
    assert!(matches!(desk.replies()[..], [(1, Err(_))]));
}

#[test]
fn no_randomness_no_sign_in() {
    let entropy = FakeEntropy::default();
    entropy.dry_up();
    assert_eq!(Secrets::new("acme", &entropy).err(), Some(NoEntropy));
}
