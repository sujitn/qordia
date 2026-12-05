//! What an app's scopes, and the desk's own, let them have.

use std::collections::BTreeSet;

use qordia_core::Scope;
use qordia_manifest::{App, RemoteState};
use qordia_types::User;

use crate::error::AuthError;

/// What every request asks for besides. Without `offline_access`, some providers replace the
/// refresh token and keep the new one to themselves.
const ALWAYS: [&str; 2] = ["offline_access", "openid"];

/// Scopes an app may have a token for, from [`check_scopes`], or the desk itself, from
/// [`state_scopes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppScopes(pub(crate) BTreeSet<Scope>);

/// The scopes `asked` for by `app`, which its manifest entry must declare.
///
/// # Errors
///
/// [`AuthError::Undeclared`] for any other scope, and for none or a malformed one.
pub fn check_scopes(app: &App, asked: &[String]) -> Result<AppScopes, AuthError> {
    let scopes = asked.iter().map(|raw| Scope::parse(raw));
    let mut scopes: BTreeSet<Scope> = scopes.collect::<Result<_, _>>()?;
    if scopes.is_empty() {
        return Err(AuthError::NoScopes);
    }
    let undeclared = scopes.difference(&app.scopes).next();
    if let Some(scope) = undeclared {
        return Err(AuthError::Undeclared {
            app: app.id.clone(),
            scope: scope.clone(),
        });
    }
    // Tokens are the same with and without these.
    scopes.retain(|scope| !ALWAYS.contains(&scope.as_str()));
    Ok(AppScopes(scopes))
}

/// The scopes of the desk's own token for the state service.
#[must_use]
pub fn state_scopes(remote: &RemoteState) -> AppScopes {
    AppScopes(remote.scopes.clone())
}

/// What `app` may know of `user`: their id with `openid`, their name with `profile`, and their
/// email address with `email`.
pub(crate) fn user_for(app: &App, user: &User) -> Result<User, AuthError> {
    check_scopes(app, &["openid".to_owned()])?;
    let may = |scope: &str| app.scopes.iter().any(|s| s.as_str() == scope);
    Ok(User {
        id: user.id.clone(),
        name: user.name.clone().filter(|_| may("profile")),
        email: user.email.clone().filter(|_| may("email")),
    })
}

/// `scopes` and those every request needs, separated by spaces.
pub(crate) fn joined(scopes: &BTreeSet<Scope>) -> String {
    let scopes = scopes.iter().map(Scope::as_str);
    let scopes: BTreeSet<&str> = scopes.chain(ALWAYS).collect();
    scopes.into_iter().collect::<Vec<_>>().join(" ")
}
