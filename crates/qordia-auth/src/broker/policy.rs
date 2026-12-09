//! What time does to the session: the desk's policy, and waits that take too long.

use core::time::Duration;

use qordia_core::Timestamp;

use super::{Broker, FASTEST_KEEP_ALIVE, Input, KEEP_ALIVE, RETRY};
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

    /// Whether the computer has just woken, as nothing came for [`ASLEEP`]. Its network may still
    /// be coming up, so an outage from before counts no more.
    pub(super) fn notice_wake(&mut self, now: Timestamp) -> bool {
        let seen = self.seen.replace(now);
        let woke = seen.is_some_and(|seen| now.saturating_since(seen) >= ASLEEP);
        if woke {
            self.failing_since = None;
        }
        woke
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
        woke: bool,
        now: Timestamp,
    ) -> Session {
        let why = session
            .live()
            .and_then(|live| self.overdue(live, idle, woke, now));
        match (session, why) {
            (Session::Active(active), Some(why)) => Session::Locked(self.end(active.lock(why))),
            (Session::Refreshing(it), Some(why)) => Session::Locked(self.end(it.lock(why))),
            (session, _) => session,
        }
    }

    /// Whether the desk may start with the session `live` of an earlier run.
    pub(super) fn may_go_on(&self, live: &Live, now: Timestamp) -> bool {
        self.auth.idle.is_none()
            && self.overdue(live, Duration::ZERO, true, now).is_none()
            && live.scopes == self.scopes()
    }

    /// How long the desk may go without asking the provider: half the offline grace, within
    /// limits, so that a desk that was in touch may be restarted or sleep for the other half.
    pub(super) fn keep_alive(&self) -> Duration {
        let within = |grace: Duration| (grace / 2).clamp(FASTEST_KEEP_ALIVE, KEEP_ALIVE);
        self.auth.offline.map_or(KEEP_ALIVE, within)
    }

    /// Whether the desk, whose requests to the provider have failed `since` then, has been cut
    /// off from it for too long: for [`RETRY`] at least, and longer than the offline grace since
    /// the provider last confirmed the session `live`. So one failure never ends it, as when the
    /// computer has just woken or a proxy has a moment's trouble.
    pub(super) fn cut_off(&self, live: &Live, since: Timestamp, now: Timestamp) -> bool {
        let Some(grace) = self.auth.offline else {
            return false;
        };
        now.saturating_since(since) >= RETRY && now.saturating_since(live.heard) >= grace
    }

    /// Why the desk's policy locks it, if it does. A desk that has just started or `woke` could
    /// not ask the provider meanwhile, so it locks too when the provider last confirmed the
    /// session longer ago than the offline grace.
    fn overdue(&self, live: &Live, idle: Duration, woke: bool, now: Timestamp) -> Option<Why> {
        let age = now.saturating_since(live.since);
        if self.auth.longest.is_some_and(|longest| age >= longest) {
            return Some(Why::Expired);
        }
        let unheard = now.saturating_since(live.heard);
        if woke && self.auth.offline.is_some_and(|grace| unheard >= grace) {
            return Some(Why::Expired);
        }
        // Signing in may take a while without the keyboard or mouse, on a phone for example.
        let idle = self.auth.idle.is_some_and(|most| idle.min(age) >= most);
        idle.then_some(Why::Idle)
    }
}
