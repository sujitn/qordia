//! What time does to the session: the desk's policy, and waits that take too long.

use core::time::Duration;

use qordia_core::Timestamp;

use super::{Broker, Input};
use crate::error::AuthError;
use crate::ports::IdpError;
use crate::session::{Live, Session, Why};

/// How long the user has to finish a sign-in.
const SIGN_IN_TIMEOUT: Duration = Duration::from_mins(10);

/// How long the desk waits for a token. The adapter gives up long before.
const REFRESH_TIMEOUT: Duration = Duration::from_mins(2);

/// The computer slept if there was no tick for this long.
const ASLEEP: Duration = Duration::from_mins(1);

impl<W> Broker<W> {
    /// The tick before this one was at `last`.
    pub(super) fn tick(
        &mut self,
        session: Session,
        last: Option<Timestamp>,
        now: Timestamp,
    ) -> Session {
        let overdue = |since, most| now.saturating_since(since) >= most;
        match session {
            Session::Active(active) => self.go_on(active, now),
            // The adapter slept too. Its answer may hold the only refresh token that still works.
            Session::Refreshing(mut it) if last.is_some_and(|last| overdue(last, ASLEEP)) => {
                it.exchange.since = now;
                Session::Refreshing(it)
            }
            Session::Refreshing(it) if overdue(it.exchange.since, REFRESH_TIMEOUT) => {
                let error = IdpError::Unreachable("it gave no answer".to_owned());
                self.refreshed(it, Err(error), now)
            }
            Session::SigningIn(it) if overdue(it.attempt.started, SIGN_IN_TIMEOUT) => {
                self.fail(it, AuthError::TimedOut)
            }
            session => session,
        }
    }

    /// How long the user has been idle. No ticks come while the computer sleeps, and what wakes it
    /// looks like its user, so the time since the last tick counts too.
    pub(super) fn idle(&self, input: &Input<W>, now: Timestamp) -> Duration {
        let told = match input {
            Input::Tick(idle) => *idle,
            _ => Duration::ZERO,
        };
        let asleep = |(then, idle): (Timestamp, Duration)| idle + now.saturating_since(then);
        self.ticked.map_or(told, |ticked| told.max(asleep(ticked)))
    }

    /// Locks the desk when its policy says so, before anything else happens.
    pub(super) fn keep_to_policy(
        &mut self,
        session: Session,
        idle: Duration,
        now: Timestamp,
    ) -> Session {
        let why = session
            .live()
            .and_then(|live| self.overdue(live, idle, now));
        match (session, why) {
            (Session::Active(active), Some(why)) => Session::Locked(self.end(active.lock(why))),
            (Session::Refreshing(it), Some(why)) => Session::Locked(self.end(it.lock(why))),
            (session, _) => session,
        }
    }

    /// Whether the desk may start with the session `live` of an earlier run.
    pub(super) fn may_go_on(&self, live: &Live, now: Timestamp) -> bool {
        self.auth.idle.is_none()
            && self.overdue(live, Duration::ZERO, now).is_none()
            && live.scopes == self.scopes()
    }

    /// Why the desk's policy locks it, if it does.
    fn overdue(&self, live: &Live, idle: Duration, now: Timestamp) -> Option<Why> {
        let age = now.saturating_since(live.since);
        if self.auth.longest.is_some_and(|longest| age >= longest) {
            return Some(Why::Expired);
        }
        // Signing in may take a while without the keyboard or mouse, on a phone for example.
        let idle = self.auth.idle.is_some_and(|most| idle.min(age) >= most);
        idle.then_some(Why::Idle)
    }
}
