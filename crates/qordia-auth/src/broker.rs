//! Drives the session: one input in, what to do about it out. Like the desktop agent, it does
//! nothing itself, so every rule here can be tested without a provider, a browser or a clock.

mod policy;
mod sign_in;

use core::time::Duration;
use std::collections::BTreeSet;
use std::mem;

use qordia_core::{Limit, Timestamp};
use qordia_manifest::{App, Auth};
use qordia_types::User;
use qordia_types::session_v1::SessionState;
use secrecy::SecretString;
use url::Url;

use crate::attempt::Secrets;
use crate::error::AuthError;
use crate::ports::{ExchangeId, IdpAnswer, IdpError, IdpRequest, Report};
use crate::scopes::{AppScopes, joined, user_for};
use crate::secret::{AccessToken, RefreshToken};
use crate::session::{Active, Exchange, Live, Refreshing, Session, SignedOut, Why};
use crate::stored;

/// The provider hears from the desk at least this often, which keeps a session there from ending
/// for idleness, and notices one that was ended.
const KEEP_ALIVE: Duration = Duration::from_mins(25);

/// The provider hears from the desk no more often than this, however short the offline grace, so
/// that a fleet of desks does not load it.
const FASTEST_KEEP_ALIVE: Duration = Duration::from_mins(5);

/// How soon the desk tries again when the provider could not be reached.
const RETRY: Duration = Duration::from_mins(1);

/// Why an answer of the wrong kind is refused.
const UNASKED: &str = "it answers another request";

/// What the broker takes. `W` is whoever waits for an answer.
#[derive(Debug)]
pub enum Input<W> {
    /// The desk starts, with what the secret store kept.
    Start(Option<SecretString>),
    /// The user signs in. The browser will come back to `redirect`.
    SignIn {
        /// Where the browser comes back to.
        redirect: Url,
        /// The secrets of this sign-in.
        secrets: Secrets,
        /// Hears how it ends.
        reply: W,
    },
    /// The sign-in ends here: the user gave up, or the browser cannot be used.
    GiveUp(AuthError),
    /// The user signs out.
    SignOut,
    /// An app asks for an access token.
    Token {
        /// The scopes.
        scopes: AppScopes,
        /// Gets the token.
        reply: W,
    },
    /// An adapter reports.
    Report(Report),
    /// Time passes. The user last touched the computer this long ago.
    Tick(Duration),
}

/// What to do, in order.
#[derive(Debug)]
pub enum Action<W> {
    /// Send the provider a request.
    Send(ExchangeId, IdpRequest),
    /// Have the provider revoke a token.
    Revoke(RefreshToken),
    /// Open the sign-in page in the browser.
    Open(Url),
    /// Stop listening for the browser.
    Stop,
    /// Keep this in the secret store, in place of what is there.
    Save(SecretString),
    /// Empty the secret store.
    Clear,
    /// Answer whoever waited: with the token they asked for, or with none once they signed in.
    Reply(W, Result<Option<AccessToken>, AuthError>),
}

/// The desk's session and those who wait for something from it.
#[derive(Debug)]
pub struct Broker<W> {
    entry: String,
    auth: Auth,
    session: Session,
    exchanges: u64,
    signing_in: Option<W>,
    waiting: Vec<(AppScopes, W)>,
    /// The last tick, and how long the user had been idle then.
    ticked: Option<(Timestamp, Duration)>,
    /// When the last input came. A minute without one, when ticks come twice a second, means the
    /// computer slept.
    seen: Option<Timestamp>,
    /// When requests to the provider began to fail, in the outage under way.
    failing_since: Option<Timestamp>,
    actions: Vec<Action<W>>,
}

impl<W> Broker<W> {
    /// A broker for the desk with the id `desk`, which signs in as `auth` says. Nobody is signed
    /// in yet.
    #[must_use]
    pub fn new(desk: &str, auth: &Auth) -> Self {
        Self {
            entry: format!("{desk} {} {}", auth.issuer, auth.client_id),
            auth: auth.clone(),
            session: Session::SignedOut(SignedOut::default()),
            exchanges: 0,
            signing_in: None,
            waiting: Vec::new(),
            ticked: None,
            seen: None,
            failing_since: None,
            actions: Vec::new(),
        }
    }

    /// How the desk signs in.
    #[must_use]
    pub const fn auth(&self) -> &Auth {
        &self.auth
    }

    /// The name of the desk's entry in the secret store.
    #[must_use]
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// The state of the session.
    #[must_use]
    pub const fn state(&self) -> SessionState {
        self.session.state()
    }

    /// The provider's id for the user, while they are signed in. Apps get theirs from
    /// [`Self::user`].
    #[must_use]
    pub fn subject(&self) -> Option<&str> {
        self.session.live().map(|live| live.user.id.as_str())
    }

    /// What `app` may know of the user: their id with `openid`, their name with `profile`, and
    /// their email address with `email`.
    ///
    /// # Errors
    ///
    /// [`AuthError::NotSignedIn`] unless the session is active, and [`AuthError::Undeclared`] for
    /// an app without `openid`.
    pub fn user(&self, app: &App) -> Result<User, AuthError> {
        let live = self.session.live().ok_or(AuthError::NotSignedIn)?;
        user_for(app, &live.user)
    }

    /// Takes one input at `now`, and returns what to do.
    pub fn handle(&mut self, now: Timestamp, input: Input<W>) -> Vec<Action<W>> {
        let woke = self.notice_wake(now);
        let session = mem::replace(&mut self.session, Session::SignedOut(SignedOut::default()));
        let session = self.keep_to_policy(session, self.idle(&input, now), woke, now);
        self.session = match input {
            Input::Start(stored) => self.start(session, stored.as_ref(), now),
            Input::SignIn {
                redirect,
                secrets,
                reply,
            } => self.sign_in(session, redirect, secrets, reply, now),
            Input::GiveUp(why) => match session {
                Session::SigningIn(it) => self.fail(it, why),
                session => session,
            },
            Input::SignOut => self.sign_out(session),
            Input::Token { scopes, reply } => self.token(session, scopes, reply, now),
            Input::Report(Report::Redirected(url)) => self.redirected(session, &url),
            Input::Report(Report::Answered(id, answer)) => self.answered(session, id, answer, now),
            Input::Tick(idle) => {
                let last = self.ticked.replace((now, idle));
                self.tick(session, last.map(|(then, _)| then), now)
            }
        };
        debug_assert!(
            self.waiting.is_empty() || matches!(self.session, Session::Refreshing(_)),
            "calls wait only for the provider"
        );
        mem::take(&mut self.actions)
    }

    /// The stored session goes on, unless the policy ends it. Nothing says how long the user was
    /// away, so a desk that locks when idle starts signed out.
    fn start(&mut self, session: Session, kept: Option<&SecretString>, now: Timestamp) -> Session {
        let Session::SignedOut(signed_out) = session else {
            return session;
        };
        let Some(kept) = kept else {
            return Session::SignedOut(signed_out);
        };
        match stored::read(kept) {
            Some(live) if self.may_go_on(&live, now) => {
                return self.go_on(signed_out.restore(live), now);
            }
            Some(live) => self.forget(live.refresh),
            None => self.actions.push(Action::Clear),
        }
        Session::SignedOut(signed_out)
    }

    fn token(&mut self, session: Session, scopes: AppScopes, reply: W, now: Timestamp) -> Session {
        let Some(live) = session.live() else {
            self.reply(reply, Err(AuthError::NotSignedIn));
            return session;
        };
        if let Some(token) = live.tokens.get(&scopes, now).cloned() {
            self.reply(reply, Ok(Some(token)));
        } else if let Err(full) = Limit::PendingTokens.check(self.waiting.len() + 1) {
            self.reply(reply, Err(full.into()));
        } else {
            self.waiting.push((scopes, reply));
        }
        match session {
            Session::Active(active) => self.go_on(active, now),
            session => session,
        }
    }

    /// Asks the provider for a sign of life when it is time, or else for the token someone waits
    /// for.
    fn go_on(&mut self, mut active: Active, now: Timestamp) -> Session {
        let scopes = if now >= active.live.due {
            // Whatever the answer, so that an app's calls cannot put off the next.
            active.live.due = now.saturating_add(self.keep_alive());
            Some(AppScopes(BTreeSet::new()))
        } else {
            self.waiting.first().map(|(scopes, _)| scopes.clone())
        };
        let Some(scopes) = scopes else {
            return Session::Active(active);
        };
        let token = active.live.refresh.clone();
        let id = self.send(IdpRequest::Refresh {
            token,
            scopes: joined(&scopes.0),
        });
        Session::Refreshing(active.refresh(Exchange {
            id,
            scopes,
            since: now,
        }))
    }

    fn answered(
        &mut self,
        session: Session,
        id: ExchangeId,
        answer: Result<IdpAnswer, IdpError>,
        now: Timestamp,
    ) -> Session {
        match (session, answer) {
            (Session::SigningIn(it), answer) if it.attempt.waits_for == Some(id) => {
                self.sign_in_answered(it, answer, now)
            }
            (Session::Refreshing(it), answer) if it.exchange.id == id => {
                self.refreshed(it, answer, now)
            }
            // Too late: the session has moved on, so nobody may use what came.
            (session, answer) => {
                if let Ok(
                    IdpAnswer::Redeemed { refresh, .. } | IdpAnswer::Refreshed { refresh, .. },
                ) = answer
                {
                    self.actions.extend(refresh.map(Action::Revoke));
                }
                session
            }
        }
    }

    fn refreshed(
        &mut self,
        it: Refreshing,
        answer: Result<IdpAnswer, IdpError>,
        now: Timestamp,
    ) -> Session {
        let (mut active, Exchange { scopes, .. }) = it.done();
        let error = match answer {
            Ok(IdpAnswer::Refreshed {
                access,
                lasts,
                refresh,
            }) => {
                // Kept before anyone gets a token, as the old one may be good no more. Under an
                // offline grace, kept each time, so that a desk started offline counts from now.
                let rotated = refresh.is_some();
                if let Some(refresh) = refresh {
                    active.live.refresh = refresh;
                }
                active.live.heard = now;
                self.failing_since = None;
                if rotated || self.auth.offline.is_some() {
                    self.save(&active.live);
                }
                self.settle(|waits| *waits == scopes, &Ok(Some(access.clone())));
                active.live.tokens.put(scopes, access, lasts, now);
                return self.go_on(active, now);
            }
            Ok(_) => IdpError::Invalid(UNASKED.to_owned()),
            Err(IdpError::Ended(_)) if scopes.0.is_empty() => {
                return Session::Locked(self.end(active.lock(Why::Expired)));
            }
            // Perhaps one API wants more of the user, so ask about the session itself.
            Err(error @ IdpError::Ended(_)) => {
                active.live.due = now;
                error
            }
            Err(error) => error,
        };
        // A provider that refuses or ends a token has answered. One out of reach, or an answer it
        // cannot have sent, as a captive portal's page, has not: then the session itself is asked
        // about within a minute, however often apps call, and only its answer may end it.
        let offline = matches!(error, IdpError::Unreachable(_) | IdpError::Invalid(_));
        if offline {
            let since = *self.failing_since.get_or_insert(now);
            active.live.due = active.live.due.min(now.saturating_add(RETRY));
            if scopes.0.is_empty() && self.cut_off(&active.live, since, now) {
                return Session::Locked(self.end(active.lock(Why::Expired)));
            }
        } else {
            self.failing_since = None;
        }
        let down = matches!(error, IdpError::Unreachable(_));
        self.settle(|waits| down || *waits == scopes, &Err(error.into()));
        self.go_on(active, now)
    }

    fn sign_out(&mut self, session: Session) -> Session {
        let signed_out = match session {
            Session::Active(active) => self.end(active.sign_out()),
            Session::Refreshing(it) => self.end(it.sign_out()),
            Session::SigningIn(it) => {
                self.stop(Err(AuthError::Cancelled));
                it.sign_out()
            }
            Session::Locked(locked) => locked.sign_out(),
            Session::SignedOut(signed_out) => signed_out,
        };
        Session::SignedOut(signed_out)
    }

    /// The session is over, with everything that waits for it, and `next` comes after.
    fn end<S>(&mut self, (next, refresh): (S, RefreshToken)) -> S {
        self.failing_since = None;
        self.forget(refresh);
        self.settle(|_| true, &Err(AuthError::NotSignedIn));
        next
    }

    fn forget(&mut self, refresh: RefreshToken) {
        self.actions
            .extend([Action::Clear, Action::Revoke(refresh)]);
    }

    /// Keeps the session for the desk's next start, if it may go on then.
    fn save(&mut self, live: &Live) {
        if self.auth.idle.is_none() {
            self.actions.extend(stored::write(live).map(Action::Save));
        }
    }

    /// Answers the calls that wait for `these` scopes.
    fn settle(
        &mut self,
        these: impl Fn(&AppScopes) -> bool,
        answer: &Result<Option<AccessToken>, AuthError>,
    ) {
        let done = self.waiting.extract_if(.., |(scopes, _)| these(scopes));
        let replies = done.map(|(_, reply)| Action::Reply(reply, answer.clone()));
        self.actions.extend(replies);
    }

    fn reply(&mut self, reply: W, answer: Result<Option<AccessToken>, AuthError>) {
        self.actions.push(Action::Reply(reply, answer));
    }

    fn send(&mut self, request: IdpRequest) -> ExchangeId {
        self.exchanges = self.exchanges.wrapping_add(1);
        let id = ExchangeId(self.exchanges);
        self.actions.push(Action::Send(id, request));
        id
    }
}
