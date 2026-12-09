//! The offline grace of machine policy: a desk that cannot reach its provider works on for that
//! long after the provider last confirmed the session, and then the session expires. A desk that
//! starts after that signs in again.

use core::time::Duration;

use proptest::prelude::*;
use qordia_auth::{IdpAnswer, IdpError, Input};
use qordia_core::Timestamp;
use qordia_types::session_v1::SessionState;
use secrecy::SecretString;

use crate::support::{Desk, desk_offline, kept, refreshed, refreshes, revoked};

/// How often these tests tick: often enough that no tick looks like the computer waking.
const STEP: Duration = Duration::from_secs(30);
const GRACE: Duration = Duration::from_mins(10);
const ALMOST: Duration = GRACE.saturating_sub(STEP);
/// How long requests must fail before a session ends.
const MINUTE: Duration = Duration::from_mins(1);
/// The desk asks about the session no more often than this.
const FLOOR: Duration = Duration::from_mins(5);
/// A step less than the time the desk asks about the session before its grace is over.
const ALMOST_MARGIN: Duration = Duration::from_secs(270);

/// What the provider answers a refresh for some scopes.
type Answer<'a> = dyn Fn(&str) -> Result<IdpAnswer, IdpError> + 'a;

/// A provider that answers every refresh with a token.
fn up() -> impl Fn(&str) -> Result<IdpAnswer, IdpError> {
    |_| Ok(refreshed("a1", None))
}

fn down(_: &str) -> Result<IdpAnswer, IdpError> {
    Err(IdpError::Unreachable("offline".to_owned()))
}

/// A captive portal or an inspecting proxy, whose page is no answer from the provider.
fn portal(_: &str) -> Result<IdpAnswer, IdpError> {
    Err(IdpError::Invalid("it has no tokens".to_owned()))
}

fn signed_in(grace: Duration) -> Desk {
    signed_in_kept(grace).0
}

/// A desk with this `grace`, signed in, and the session it keeps for its next start.
fn signed_in_kept(grace: Duration) -> (Desk, Option<SecretString>) {
    let mut desk = desk_offline(grace);
    desk.sign_in("alice", "r1");
    let stored = kept(&desk.take()).pop().flatten();
    (desk, stored)
}

/// A desk with this `grace` started at `at` with the session `stored`.
fn restarted(grace: Duration, stored: Option<SecretString>, at: Timestamp) -> Desk {
    let mut desk = desk_offline(grace);
    desk.now = at;
    desk.give(Input::Start(stored));
    desk
}

/// Answers each refresh the desk has asked for since its action `from`, and those it asks for
/// then, with `answer`. Returns how many it answered. A desk that asks on and on fails the test.
fn answer_from(desk: &mut Desk, mut from: usize, answer: &Answer<'_>) -> usize {
    let mut answered = 0;
    while from < desk.actions.len() {
        assert!(answered < 16, "the desk keeps asking at once");
        let asked = refreshes(&desk.actions[from..]);
        from = desk.actions.len();
        for (id, scopes) in asked {
            desk.report(id, answer(&scopes));
            answered += 1;
        }
    }
    answered
}

/// Checks that the session of `desk` is still active, and expires once its provider has been out
/// of reach for one more minute.
fn lasts_one_more_minute(desk: &mut Desk) {
    assert_eq!(desk.broker.state(), SessionState::Active);
    let until = desk.now.saturating_add(MINUTE);
    run_until(desk, until, &down);
    assert_eq!(desk.broker.state(), SessionState::Expired);
}

/// Checks that the session of `desk`, last confirmed at `heard`, is active as its grace is over,
/// and expires a minute later, when the provider answers with `answer`.
fn expires_after_grace(desk: &mut Desk, heard: Timestamp, answer: &Answer<'_>) {
    run_until(desk, heard.saturating_add(GRACE), answer);
    assert_eq!(desk.broker.state(), SessionState::Active);
    run_until(desk, heard.saturating_add(GRACE + MINUTE), answer);
    assert_eq!(desk.broker.state(), SessionState::Expired);
}

/// Ticks every [`STEP`] until `until`, and answers what the desk asks with `answer`.
fn run_until(desk: &mut Desk, until: Timestamp, answer: &Answer<'_>) {
    while desk.now < until {
        let from = desk.actions.len();
        desk.pass(STEP);
        answer_from(desk, from, answer);
    }
}

#[test]
fn a_desk_cut_off_from_its_provider_locks_when_its_grace_is_over() {
    for cut_off in [&down as &Answer<'_>, &portal] {
        let mut desk = signed_in(GRACE);
        let heard = desk.now;
        expires_after_grace(&mut desk, heard, cut_off);
        assert!(matches!(kept(&desk.actions)[..], [None]));
        assert_eq!(revoked(&desk.actions), ["r1"]);
        // At 5 minutes, then 1, 1 and 2 minutes later, as the grace ends, and a minute after.
        assert_eq!(refreshes(&desk.actions).len(), 6);
    }
}

/// One failure is not an outage, as when a proxy has a moment's trouble, and an answer that comes
/// after the grace keeps the session too. With a short grace, the desk asks only every 5 minutes,
/// so its first failure comes after the grace.
#[test]
fn a_desk_locks_only_once_its_requests_fail_for_a_minute() {
    let mut desk = signed_in(Duration::from_mins(2));
    let heard = desk.now;
    run_until(&mut desk, heard.saturating_add(FLOOR + STEP), &down);
    assert_eq!(desk.broker.state(), SessionState::Active);
    desk.take();
    desk.pass(STEP);
    let (id, _, _) = desk.sent_refresh();
    desk.pass(Duration::from_secs(20));
    desk.report(id, Ok(refreshed("a1", None)));
    // The next outage gets its own minute.
    let heard = desk.now;
    run_until(&mut desk, heard.saturating_add(FLOOR), &down);
    lasts_one_more_minute(&mut desk);
}

/// Only the session's own check may end it: a provider that refuses an app's request has
/// answered, and an app's requests that fail while the session's succeed do not end it, even
/// with no grace.
#[test]
fn the_requests_of_apps_do_not_end_a_session_the_provider_confirms() {
    let refused = IdpError::Refused("unknown scope".to_owned());
    for error in [refused, IdpError::Invalid("it has no tokens".to_owned())] {
        let answer = |scopes: &str| {
            if scopes.contains("trades") {
                return Err(error.clone());
            }
            Ok(refreshed("a1", None))
        };
        let mut desk = signed_in(Duration::ZERO);
        for reply in 0..6 {
            let from = desk.actions.len();
            desk.ask("trades", reply);
            desk.pass(STEP);
            answer_from(&mut desk, from, &answer);
        }
        assert_eq!(desk.broker.state(), SessionState::Active, "{error:?}");
    }
}

/// The desk asks the provider about the session in time, however often apps call.
#[test]
fn the_calls_of_apps_do_not_put_off_asking_about_the_session() {
    let mut desk = signed_in(GRACE);
    for _ in 0..2 {
        desk.wait(Duration::from_mins(2));
        desk.ask("trades", 1);
        let (id, _) = desk.sent();
        desk.report(id, Err(IdpError::Refused("unknown scope".to_owned())));
    }
    desk.pass(MINUTE);
    let (_, _, scopes) = desk.sent_refresh();
    assert_eq!(scopes, "offline_access openid");
}

/// A restart does not make the grace longer, as the desk keeps when it last heard from the
/// provider, even when no new refresh token came.
#[test]
fn a_restart_counts_from_the_last_answer() {
    let mut desk = signed_in(GRACE);
    let signed = desk.now;
    run_until(&mut desk, signed.saturating_add(GRACE), &up());
    let heard = desk.now;
    let stored = kept(&desk.take()).pop().flatten();
    let mut again = restarted(GRACE, stored, heard.saturating_add(FLOOR));
    answer_from(&mut again, 0, &down);
    expires_after_grace(&mut again, heard, &down);
}

/// A desk that could not ask the provider for longer than the grace, as it was not running, asks
/// the user to sign in again, whether or not the provider answers now.
#[test]
fn a_desk_started_past_its_grace_signs_in_again() {
    let (desk, stored) = signed_in_kept(GRACE);
    let again = restarted(GRACE, stored, desk.now.saturating_add(GRACE));
    assert_eq!(again.broker.state(), SessionState::SignedOut);
    assert_eq!(revoked(&again.actions), ["r1"]);
    // With no grace, a kept session could never start, so none is kept.
    assert!(signed_in_kept(Duration::ZERO).1.is_none());
}

/// A desk that wakes asks its provider about the session at once, and goes on when it answers,
/// even past its grace. Its network may not be up yet, so an outage from before it slept counts no
/// more: the session expires once its requests have failed for a minute after the wake.
#[test]
fn a_desk_that_wakes_asks_its_provider() {
    for slept in [Duration::from_mins(2), GRACE + MINUTE] {
        let mut desk = signed_in(GRACE);
        desk.now = desk.now.saturating_add(slept);
        desk.pass(STEP);
        let (id, _, scopes) = desk.sent_refresh();
        assert_eq!(scopes, "offline_access openid");
        desk.report(id, Ok(refreshed("a1", None)));
        assert_eq!(desk.broker.state(), SessionState::Active);
    }

    let mut desk = signed_in(GRACE);
    let heard = desk.now;
    run_until(&mut desk, heard.saturating_add(ALMOST), &down);
    desk.take();
    desk.now = heard.saturating_add(GRACE + MINUTE);
    desk.ask("trades", 1);
    let (id, _, _) = desk.sent_refresh();
    desk.report(id, down(""));
    lasts_one_more_minute(&mut desk);
}

/// Whatever the grace, a provider that answers keeps the desk open, and one that has gone quiet
/// ends the session a minute after the grace at the soonest, and no later than a minute after the
/// desk next asks, which it does every 5 minutes at the most often.
#[test]
fn a_quiet_provider_ends_the_session_in_time() {
    for &(minutes, _) in graces() {
        let grace = Duration::from_mins(minutes);
        let mut desk = signed_in(grace);
        let start = desk.now;
        run_until(
            &mut desk,
            start.saturating_add(Duration::from_hours(1)),
            &up(),
        );
        assert_eq!(desk.broker.state(), SessionState::Active, "{minutes}");

        let mut desk = signed_in(grace);
        let heard = desk.now;
        let latest = heard.saturating_add(grace.max(FLOOR) + MINUTE + STEP);
        while desk.broker.state() == SessionState::Active && desk.now < latest {
            let next = desk.now.saturating_add(STEP);
            run_until(&mut desk, next, &down);
        }
        assert_eq!(desk.broker.state(), SessionState::Expired, "{minutes}");
        assert!(
            desk.now.saturating_since(heard) >= grace + MINUTE,
            "{minutes}"
        );
    }
}

/// The desk asks the provider 5 minutes before the grace is over, but only every 5 to 25 minutes.
/// So with a grace over 5 minutes, a desk stopped just as it was due to ask keeps its session when
/// started again at once, and from 10 minutes, when started again up to 5 minutes later.
#[test]
fn a_desk_in_touch_with_its_provider_may_be_restarted() {
    for &(minutes, check) in graces() {
        let grace = Duration::from_mins(minutes);
        let (mut desk, stored) = signed_in_kept(grace);
        let signed = desk.now;
        while refreshes(&desk.actions).is_empty() && desk.now.saturating_since(signed) < GRACE * 6 {
            desk.pass(STEP);
        }
        let asked = desk.now;
        assert_eq!(asked.saturating_since(signed), Duration::from_mins(check));
        for (later, kept_on) in [
            (Duration::ZERO, minutes > 5),
            (ALMOST_MARGIN, minutes >= 10),
        ] {
            let again = restarted(grace, stored.clone(), asked.saturating_add(later));
            let started = again.broker.state() != SessionState::SignedOut;
            assert_eq!(started, kept_on, "{minutes} {later:?}");
        }
    }
}

/// The graces these tests try, in minutes, and when the desk first asks about the session under
/// each: 5 minutes before the grace is over, but only every 5 to 25 minutes.
fn graces() -> &'static [(u64, u64)] {
    if cfg!(miri) {
        &[(0, 5), (26, 21)]
    } else {
        &[
            (0, 5),
            (1, 5),
            (4, 5),
            (5, 5),
            (6, 5),
            (9, 5),
            (10, 5),
            (24, 19),
            (25, 20),
            (26, 21),
            (30, 25),
            (31, 25),
            (60, 25),
        ]
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 2 } else { 64 }))]

    /// However the provider comes and goes, a session ends only once the provider has gone
    /// unheard for the grace and a minute more.
    #[test]
    fn a_session_ends_only_when_its_provider_is_long_unheard(
        minutes in 0..=60_u64,
        reachable in prop::collection::vec(any::<bool>(), 1..=180),
    ) {
        let grace = Duration::from_mins(minutes);
        let mut desk = signed_in(grace);
        let mut heard = desk.now;
        let reached = up();
        for now_up in reachable {
            let from = desk.actions.len();
            desk.pass(STEP);
            let answer: &Answer<'_> = if now_up { &reached } else { &down };
            if answer_from(&mut desk, from, answer) > 0 && now_up {
                heard = desk.now;
            }
            if desk.broker.state() == SessionState::Expired {
                prop_assert!(desk.now.saturating_since(heard) >= grace + MINUTE);
                return Ok(());
            }
            prop_assert_eq!(desk.broker.state(), SessionState::Active);
        }
    }
}
