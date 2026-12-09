//! What time does to the session: the desk's policy, and waits that take too long.

use core::time::Duration;

use qordia_core::Timestamp;

use super::{Action, Broker, Input};
use crate::error::AuthError;
use crate::ports::IdpError;
use crate::session::{Live, Session, Why};
use crate::stored;

/// How long the user has to finish a sign-in.
const SIGN_IN_TIMEOUT: Duration = Duration::from_mins(10);

/// How long the desk waits for a token. The adapter gives up long before.
const REFRESH_TIMEOUT: Duration = Duration::from_mins(2);

/// The provider hears from the desk at least this often, which keeps a session there from ending
/// for idleness, and notices one that was ended.
const KEEP_ALIVE: Duration = Duration::from_mins(25);

/// The provider hears from the desk no more often than this, however short the offline grace, so
/// that a fleet of desks does not load it.
const FASTEST_KEEP_ALIVE: Duration = Duration::from_mins(5);

/// Under an offline grace, the provider hears from the desk at least this long before the grace
/// is over, so that a desk in touch with it may be down that long, as for a restart, and keep its
/// session.
const GRACE_MARGIN: Duration = Duration::from_mins(5);

/// How soon the desk tries again when the provider could not be reached.
const RETRY: Duration = Duration::from_mins(1);

/// The computer slept if there was no tick, or no input, for this long.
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

    /// A computer that has just woken, as nothing came for [`ASLEEP`], may still be bringing its
    /// network up, so an outage from before it slept counts no more. Much may have changed
    /// meanwhile, so the desk asks the provider about the session at once.
    pub(super) fn notice_wake(&mut self, now: Timestamp) {
        let seen = self.seen.replace(now);
        if seen.is_some_and(|seen| now.saturating_since(seen) >= ASLEEP) {
            self.failing_since = None;
            if let Some(live) = self.session.live_mut() {
                live.due = live.due.min(now);
            }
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

    /// Whether the desk may start with the session `live` of an earlier run. It may not when the
    /// provider last confirmed it longer ago than the offline grace, as the desk could not ask
    /// meanwhile, whether or not the provider answers now.
    pub(super) fn may_go_on(&self, live: &Live, now: Timestamp) -> bool {
        self.auth.idle.is_none()
            && self.overdue(live, Duration::ZERO, now).is_none()
            && !self.unconfirmed(live, now)
            && live.fingerprint == self.fingerprint()
    }

    /// Keeps the session for the desk's next start, if it may go on then.
    pub(super) fn save(&mut self, live: &Live) {
        if self.may_go_on(live, live.heard) {
            let kept = stored::write(live, self.auth.roles.as_ref());
            self.actions.extend(kept.map(Action::Save));
        }
    }

    /// How long the desk may go without asking the provider: until [`GRACE_MARGIN`] before the
    /// offline grace is over, within limits.
    pub(super) fn keep_alive(&self) -> Duration {
        let within = |grace: Duration| grace.saturating_sub(GRACE_MARGIN);
        let wanted = self.auth.offline.map_or(KEEP_ALIVE, within);
        wanted.clamp(FASTEST_KEEP_ALIVE, KEEP_ALIVE)
    }

    /// Whether the desk, whose requests to the provider have failed `since` then, has been cut
    /// off from it for too long: its offline grace is over, and its requests have failed for
    /// [`RETRY`] since. So one failure never ends the session, as when a proxy has a moment's
    /// trouble.
    pub(super) fn cut_off(&self, live: &Live, since: Timestamp, now: Timestamp) -> bool {
        let ends = self.grace_ends(live);
        ends.is_some_and(|ends| now >= since.max(ends).saturating_add(RETRY))
    }

    /// When to ask about the session `live` again, after a request failed at `now` in an outage
    /// under way `since` then. The trouble may be brief, so after a gap that doubles from
    /// [`RETRY`] to [`FASTEST_KEEP_ALIVE`]; but also as the offline grace ends, and once it has,
    /// when the desk would be [`Self::cut_off`].
    pub(super) fn ask_again(&self, live: &Live, since: Timestamp, now: Timestamp) -> Timestamp {
        let gap = now.saturating_since(since).clamp(RETRY, FASTEST_KEEP_ALIVE);
        let next = now.saturating_add(gap);
        match self.grace_ends(live) {
            Some(ends) if now >= ends => since.max(ends).saturating_add(RETRY),
            Some(ends) => next.min(ends),
            None => next,
        }
    }

    /// Whether the provider last confirmed the session `live` longer ago than the offline grace.
    fn unconfirmed(&self, live: &Live, now: Timestamp) -> bool {
        self.grace_ends(live).is_some_and(|ends| now >= ends)
    }

    /// When the offline grace of the session `live` is over, if there is one.
    fn grace_ends(&self, live: &Live) -> Option<Timestamp> {
        let grace = self.auth.offline?;
        Some(live.heard.saturating_add(grace))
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
