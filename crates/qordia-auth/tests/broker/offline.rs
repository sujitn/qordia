//! The offline grace of machine policy: a desk that cannot reach its provider works on for that
//! long after the provider last confirmed the session, and then the session expires.

use core::time::Duration;

use proptest::prelude::*;
use qordia_auth::{IdpAnswer, IdpError, Input};
use qordia_core::Timestamp;
use qordia_types::session_v1::SessionState;

use crate::support::{Desk, desk_offline, kept, refreshed, refreshes, revoked};

/// How often these tests tick: often enough that no tick looks like the computer waking.
const STEP: Duration = Duration::from_secs(30);
const GRACE: Duration = Duration::from_mins(10);
const ALMOST: Duration = GRACE.saturating_sub(STEP);
/// How long requests must fail before a session ends.
const MINUTE: Duration = Duration::from_mins(1);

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
    let mut desk = desk_offline(grace);
    desk.sign_in("alice", "r1");
    desk.take();
    desk
}

/// Answers each refresh the desk has asked for since its action `from`, and those it asks for
/// then, with `answer`. Returns how many it answered.
fn answer_from(desk: &mut Desk, mut from: usize, answer: &Answer<'_>) -> usize {
    let mut answered = 0;
    while from < desk.actions.len() {
        let asked = refreshes(&desk.actions[from..]);
        from = desk.actions.len();
        for (id, scopes) in asked {
            desk.report(id, answer(&scopes));
            answered += 1;
        }
    }
    answered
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
        run_until(&mut desk, heard.saturating_add(GRACE), cut_off);
        assert_eq!(desk.broker.state(), SessionState::Active);
        run_until(&mut desk, heard.saturating_add(GRACE + MINUTE), cut_off);
        assert_eq!(desk.broker.state(), SessionState::Expired);
        assert!(matches!(kept(&desk.actions)[..], [None]));
        assert_eq!(revoked(&desk.actions), ["r1"]);
    }
}

/// One failure is not an outage, as when a proxy has a moment's trouble, and an answer that comes
/// after the grace keeps the session too.
#[test]
fn a_desk_locks_only_once_its_requests_fail_for_a_minute() {
    let mut desk = signed_in(GRACE);
    let heard = desk.now;
    run_until(&mut desk, heard.saturating_add(GRACE + STEP), &down);
    assert_eq!(desk.broker.state(), SessionState::Active);
    desk.take();
    desk.pass(STEP);
    let (id, _, _) = desk.sent_refresh();
    desk.pass(Duration::from_secs(20));
    desk.report(id, Ok(refreshed("a1", None)));
    assert_eq!(desk.broker.state(), SessionState::Active);
    // The provider was heard from just now, so the grace starts again, and the next outage gets
    // its own minute.
    let heard = desk.now;
    run_until(&mut desk, heard.saturating_add(GRACE), &down);
    assert_eq!(desk.broker.state(), SessionState::Active);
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
        desk.pass(Duration::from_mins(4));
        desk.ask("trades", 1);
        let (id, _) = desk.sent();
        desk.report(id, Err(IdpError::Refused("unknown scope".to_owned())));
    }
    desk.pass(Duration::from_mins(2));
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
    let mut again = desk_offline(GRACE);
    again.now = heard.saturating_add(Duration::from_mins(5));
    again.give(Input::Start(stored));
    answer_from(&mut again, 0, &down);
    run_until(&mut again, heard.saturating_add(ALMOST), &down);
    assert_eq!(again.broker.state(), SessionState::Active);
    run_until(&mut again, heard.saturating_add(GRACE), &down);
    assert_eq!(again.broker.state(), SessionState::Expired);
}

/// After a restart or a wake past the grace, the network may still be coming up: the first
/// failure does not end the session, nor does an outage from before the computer slept.
#[test]
fn a_restart_or_a_wake_gives_the_network_a_minute() {
    let mut desk = desk_offline(GRACE);
    desk.sign_in("alice", "r1");
    let stored = kept(&desk.take()).remove(0);
    let mut again = desk_offline(GRACE);
    again.now = desk.now.saturating_add(Duration::from_hours(1));
    again.give(Input::Start(stored));
    let (id, _, _) = again.sent_refresh();
    again.report(id, down(""));
    assert_eq!(again.broker.state(), SessionState::Active);
    let until = again.now.saturating_add(MINUTE);
    run_until(&mut again, until, &down);
    assert_eq!(again.broker.state(), SessionState::Expired);

    let mut woken = signed_in(GRACE);
    let heard = woken.now;
    run_until(&mut woken, heard.saturating_add(GRACE), &down);
    woken.take();
    // The computer sleeps, and an app calls before the first tick.
    woken.now = woken.now.saturating_add(Duration::from_hours(1));
    woken.ask("trades", 1);
    let (id, _, _) = woken.sent_refresh();
    woken.report(id, down(""));
    assert_eq!(woken.broker.state(), SessionState::Active);
    let until = woken.now.saturating_add(MINUTE);
    run_until(&mut woken, until, &down);
    assert_eq!(woken.broker.state(), SessionState::Expired);
}

/// Whatever the grace, a provider that answers keeps the desk open, and one that has gone quiet
/// ends the session no sooner than the grace, and no later than a minute after the desk next
/// asks, which it does every 5 minutes at the most often.
#[test]
fn a_quiet_provider_ends_the_session_in_time() {
    let graces: &[u64] = if cfg!(miri) {
        &[0, 26]
    } else {
        &[0, 1, 4, 5, 6, 24, 25, 26, 60]
    };
    for &minutes in graces {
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
        let latest = heard.saturating_add(grace.max(Duration::from_mins(5)) + MINUTE + STEP);
        while desk.broker.state() == SessionState::Active && desk.now < latest {
            let next = desk.now.saturating_add(STEP);
            run_until(&mut desk, next, &down);
        }
        assert_eq!(desk.broker.state(), SessionState::Expired, "{minutes}");
        assert!(desk.now.saturating_since(heard) >= grace, "{minutes}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(if cfg!(miri) { 2 } else { 64 }))]

    /// However the provider comes and goes, a session ends only once the provider has gone
    /// unheard for the grace, and for a minute at least.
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
                prop_assert!(desk.now.saturating_since(heard) >= grace.max(MINUTE));
                return Ok(());
            }
            prop_assert_eq!(desk.broker.state(), SessionState::Active);
        }
    }
}
