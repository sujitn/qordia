//! Access tokens, and what ends a session.

use core::time::Duration;

use qordia_auth::{AuthError, IdpError, IdpRequest, Input};
use qordia_core::Limit;
use qordia_types::session_v1::SessionState;
use serde_json::json;

use crate::support::{Desk, desk, kept, redeemed, refreshed, revoked};

fn signed_in() -> Desk {
    let mut desk = desk(&json!({}));
    desk.sign_in("alice", "r1");
    desk.take();
    desk
}

fn got(reply: u32, token: &str) -> (u32, Result<Option<String>, AuthError>) {
    (reply, Ok(Some(token.to_owned())))
}

#[test]
fn a_token_is_asked_for_once_and_reused_until_near_its_end() {
    let mut desk = signed_in();
    desk.ask("trades", 1);
    let (id, token, scopes) = desk.sent_refresh();
    assert_eq!(
        (token.as_str(), scopes.as_str()),
        ("r1", "offline_access openid trades")
    );
    desk.ask("trades", 2);
    assert!(desk.take().is_empty());
    desk.report(id, Ok(refreshed("a1", None)));
    assert_eq!(desk.replies(), [got(1, "a1"), got(2, "a1")]);
    desk.ask("trades", 3);
    assert_eq!(desk.replies(), [got(3, "a1")]);
    // The last five minutes of its hour are not handed out.
    desk.now = desk.now.saturating_add(Duration::from_mins(55));
    desk.ask("trades", 4);
    desk.sent();
}

#[test]
fn other_scopes_wait_their_turn_for_the_new_refresh_token() {
    let mut desk = signed_in();
    desk.ask("trades", 1);
    let (id, _) = desk.sent();
    desk.ask("openid", 2);
    desk.report(id, Ok(refreshed("a1", Some("r2"))));
    // Kept before the access token goes out.
    assert!(matches!(kept(&desk.actions[..1])[..], [Some(_)]));
    let (id, token, scopes) = desk.sent_refresh();
    assert_eq!(
        (token.as_str(), scopes.as_str()),
        ("r2", "offline_access openid")
    );
    desk.report(id, Ok(refreshed("a2", None)));
    assert_eq!(desk.replies(), [got(2, "a2")]);
}

#[test]
fn a_refusal_fails_the_call_and_an_outage_every_call() {
    let mut desk = signed_in();
    desk.ask("trades", 1);
    let (first, _) = desk.sent();
    desk.ask("openid", 2);
    let refused = IdpError::Refused("unknown scope".to_owned());
    desk.report(first, Err(refused.clone()));
    let next = desk.actions.iter().find_map(|action| match action {
        qordia_auth::Action::Send(id, _) => Some(*id),
        _ => None,
    });
    assert_eq!(desk.replies(), [(1, Err(refused.into()))]);
    desk.ask("trades", 3);
    let down = IdpError::Unreachable("offline".to_owned());
    desk.report(next.unwrap(), Err(down.clone()));
    let down = AuthError::from(down);
    assert_eq!(desk.replies(), [(2, Err(down.clone())), (3, Err(down))]);
    assert_eq!(desk.broker.state(), SessionState::Active);
    desk.ask("trades", 4);
    desk.sent();
}

#[test]
fn one_api_that_wants_more_of_the_user_does_not_lock_the_desk() {
    let mut desk = signed_in();
    desk.ask("trades", 1);
    let (id, _) = desk.sent();
    let more = IdpError::Ended("show a second factor".to_owned());
    desk.report(id, Err(more.clone()));
    let asked = desk.actions.iter().find_map(|action| match action {
        qordia_auth::Action::Send(id, IdpRequest::Refresh { scopes, .. }) => Some((*id, scopes)),
        _ => None,
    });
    let (id, scopes) = asked.unwrap();
    assert_eq!(scopes, "offline_access openid");
    assert_eq!(desk.replies(), [(1, Err(more.clone().into()))]);
    desk.report(id, Ok(refreshed("a1", None)));
    assert_eq!(desk.broker.state(), SessionState::Active);
}

#[test]
fn the_provider_hears_from_an_idle_desk() {
    let mut desk = signed_in();
    desk.pass(Duration::from_mins(24));
    assert!(desk.take().is_empty());
    desk.pass(Duration::from_mins(1));
    let (id, _, scopes) = desk.sent_refresh();
    assert_eq!(scopes, "offline_access openid");
    desk.report(id, Err(IdpError::Unreachable("offline".to_owned())));
    assert!(desk.take().is_empty(), "the next try waits its turn");
    desk.pass(Duration::from_mins(1));
    let (id, _) = desk.sent();
    desk.report(id, Err(IdpError::Ended("disabled".to_owned())));
    assert_eq!(desk.broker.state(), SessionState::Expired);
    assert!(matches!(kept(&desk.actions)[..], [None]));
}

#[test]
fn a_locked_desk_gives_no_tokens() {
    let mut desk = desk(&json!({ "maxMinutes": 60 }));
    desk.ask("trades", 0);
    assert_eq!(desk.replies(), [(0, Err(AuthError::NotSignedIn))]);
    desk.sign_in("alice", "r1");
    desk.take();
    desk.ask("trades", 1);
    let (id, _) = desk.sent();
    desk.pass(Duration::from_hours(1));
    assert_eq!(desk.broker.state(), SessionState::Expired);
    assert_eq!(revoked(&desk.actions), ["r1"]);
    assert_eq!(desk.replies(), [(1, Err(AuthError::NotSignedIn))]);
    // The answer comes too late, with a token that must not live on.
    desk.report(id, Ok(refreshed("a1", Some("r2"))));
    assert_eq!(revoked(&desk.take()), ["r2"]);
    desk.ask("trades", 2);
    assert_eq!(desk.replies(), [(2, Err(AuthError::NotSignedIn))]);
}

#[test]
fn a_sign_in_that_ends_too_late_is_revoked() {
    let mut desk = desk(&json!({}));
    let page = desk.at_the_provider();
    let id = desk.come_back(&page);
    desk.give(Input::SignOut);
    desk.take();
    let claims = desk.claims(&page, &json!({}));
    desk.report(id, Ok(redeemed(claims, "r1")));
    assert_eq!(revoked(&desk.actions), ["r1"]);
    assert_eq!(desk.broker.state(), SessionState::SignedOut);
}

#[test]
fn the_waiting_calls_are_capped_at_the_boundary() {
    let mut desk = signed_in();
    let max = Limit::PendingTokens.max();
    for _ in 0..max {
        desk.ask("trades", 0);
    }
    desk.sent();
    desk.ask("trades", 1);
    let full = Limit::PendingTokens.check(max + 1).unwrap_err();
    assert_eq!(desk.replies(), [(1, Err(full.into()))]);
}

#[test]
fn a_lost_answer_fails_the_calls_that_wait_for_it() {
    let mut desk = signed_in();
    desk.ask("trades", 1);
    desk.sent();
    desk.pass(Duration::from_mins(2));
    assert!(matches!(
        desk.replies()[..],
        [(1, Err(AuthError::Provider(_)))]
    ));
    desk.ask("trades", 2);
    desk.sent();
}

#[test]
fn an_answer_may_come_after_the_computer_slept() {
    let mut desk = signed_in();
    desk.pass(Duration::ZERO);
    desk.ask("trades", 1);
    let (id, _) = desk.sent();
    desk.pass(Duration::from_hours(1));
    assert!(desk.take().is_empty());
    desk.report(id, Ok(refreshed("a1", Some("r2"))));
    assert_eq!(revoked(&desk.actions), [""; 0]);
    let (_, token, _) = desk.sent_refresh();
    assert_eq!(token, "r2");
}

#[test]
fn a_desk_that_slept_past_its_limits_wakes_locked() {
    let mut desk = desk(&json!({ "idleMinutes": 15 }));
    desk.sign_in("alice", "r1");
    desk.idle(Duration::from_mins(10));
    desk.now = desk.now.saturating_add(Duration::from_mins(5));
    desk.take();
    // Waking looks like the user, and an app may be first to notice.
    desk.ask("trades", 1);
    assert_eq!(desk.replies(), [(1, Err(AuthError::NotSignedIn))]);
    assert_eq!(desk.broker.state(), SessionState::Locked);
}
