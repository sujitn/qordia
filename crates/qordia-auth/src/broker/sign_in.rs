//! Signing in: discovery, the browser, the code, and who it was.

use qordia_core::Timestamp;
use url::Url;

use super::{Action, Broker};
use crate::attempt::{Attempt, Secrets};
use crate::claims::Claims;
use crate::error::AuthError;
use crate::ports::{IdpAnswer, IdpError, IdpRequest};
use crate::scopes::joined;
use crate::secret::{RefreshToken, hash};
use crate::session::{Live, Session, SigningIn};
use crate::tokens::Tokens;

impl<W> Broker<W> {
    /// Starts a sign-in, in place of one under way.
    pub(super) fn sign_in(
        &mut self,
        session: Session,
        redirect: Url,
        secrets: Secrets,
        reply: W,
        now: Timestamp,
    ) -> Session {
        let session = match session {
            Session::SigningIn(it) => {
                self.tell(Err(AuthError::Cancelled));
                it.give_up()
            }
            session => session,
        };
        let attempt = |id| Attempt {
            redirect,
            secrets,
            started: now,
            waits_for: Some(id),
        };
        let signing_in = match session {
            Session::SignedOut(it) => it.sign_in(attempt(self.send(IdpRequest::Discover))),
            Session::Locked(it) => it.sign_in(attempt(self.send(IdpRequest::Discover))),
            signed_in => {
                self.actions.push(Action::Stop);
                self.reply(reply, Ok(None));
                return signed_in;
            }
        };
        self.signing_in = Some(reply);
        Session::SigningIn(signing_in)
    }

    /// The provider answered what the sign-in waits for.
    pub(super) fn sign_in_answered(
        &mut self,
        mut it: SigningIn,
        answer: Result<IdpAnswer, IdpError>,
        now: Timestamp,
    ) -> Session {
        let error = match answer {
            Ok(IdpAnswer::Discovered(authorization)) => {
                let page = it.attempt.page(authorization, &self.auth);
                self.actions.push(Action::Open(page));
                it.attempt.waits_for = None;
                return Session::SigningIn(it);
            }
            Ok(IdpAnswer::Redeemed { claims, refresh }) => {
                match self.who(&it.attempt, claims, refresh, now) {
                    Ok(live) => return self.signed_in(it, live),
                    Err(error) => error,
                }
            }
            Ok(IdpAnswer::Refreshed { .. }) => IdpError::Invalid(super::UNASKED.to_owned()),
            Err(error) => error,
        };
        self.fail(it, error.into())
    }

    /// The browser came back.
    pub(super) fn redirected(&mut self, session: Session, url: &Url) -> Session {
        let Session::SigningIn(mut it) = session else {
            return session;
        };
        if it.attempt.waits_for.is_some() {
            return Session::SigningIn(it);
        }
        match it.attempt.code(url) {
            Some(Ok(code)) => {
                let id = self.send(IdpRequest::Redeem {
                    code,
                    verifier: it.attempt.secrets.verifier.clone(),
                    redirect: it.attempt.redirect.clone(),
                });
                it.attempt.waits_for = Some(id);
                Session::SigningIn(it)
            }
            Some(Err(error)) => self.fail(it, error.into()),
            None => Session::SigningIn(it),
        }
    }

    /// Ends the sign-in without one.
    pub(super) fn fail(&mut self, it: SigningIn, error: AuthError) -> Session {
        self.stop(Err(error));
        it.give_up()
    }

    /// Stops listening for the browser, and says how the sign-in ended.
    pub(super) fn stop(&mut self, how: Result<(), AuthError>) {
        self.actions.push(Action::Stop);
        self.tell(how);
    }

    fn tell(&mut self, how: Result<(), AuthError>) {
        if let Some(reply) = self.signing_in.take() {
            self.reply(reply, how.map(|()| None));
        }
    }

    fn signed_in(&mut self, it: SigningIn, live: Live) -> Session {
        match it.signed_in(live) {
            Ok(active) => {
                self.save(&active.live);
                self.stop(Ok(()));
                Session::Active(active)
            }
            Err((locked, refresh)) => {
                self.actions.push(Action::Revoke(refresh));
                self.stop(Err(AuthError::SomeoneElse));
                Session::Locked(locked)
            }
        }
    }

    /// The session of whoever signed in.
    fn who(
        &mut self,
        attempt: &Attempt,
        claims: Result<Box<Claims>, IdpError>,
        refresh: Option<RefreshToken>,
        now: Timestamp,
    ) -> Result<Live, IdpError> {
        let none = || IdpError::Invalid("it has no refresh token for the desk".to_owned());
        let refresh = refresh.ok_or_else(none)?;
        let granted = claims.as_ref().ok().zip(self.auth.roles.as_ref());
        let granted = granted.map(|(claims, roles)| claims.granted(roles));
        let missing = granted
            .as_ref()
            .and_then(|granted| granted.as_ref().err().copied());
        match claims.and_then(|claims| claims.user(&self.auth, attempt, now)) {
            Ok(user) => Ok(Live {
                user,
                roles: granted.and_then(Result::ok).unwrap_or_default(),
                missing,
                since: now,
                refresh,
                fingerprint: self.fingerprint(),
                tokens: Tokens::default(),
                due: now.saturating_add(self.keep_alive()),
                heard: now,
            }),
            Err(error) => {
                self.actions.push(Action::Revoke(refresh));
                Err(error)
            }
        }
    }

    /// A hash of how the desk signs the user in: the scopes it asks for, and how it grants roles.
    /// A session kept under another does not go on, so that its roles are never stale.
    pub(super) fn fingerprint(&self) -> String {
        let scopes = joined(&self.auth.scopes);
        let Some(roles) = &self.auth.roles else {
            return hash(&scopes);
        };
        // In order, as the maps and sets are, so the same roles always hash the same.
        let grants = serde_json::to_string(&(&roles.claim, &roles.grants)).unwrap_or_default();
        hash(&format!("{scopes}\n{grants}"))
    }
}
