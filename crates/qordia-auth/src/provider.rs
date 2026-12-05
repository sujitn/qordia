//! The provider's discovery document.

use qordia_manifest::check_network;
use serde::Deserialize;
use url::Url;

use crate::ports::IdpError;

/// Where the provider takes each kind of request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    /// Where the browser goes to sign in.
    pub authorization: Url,
    /// Where codes and refresh tokens are swapped for tokens.
    pub token: Url,
    /// Its public keys, as a JWKS document.
    pub keys: Url,
    /// Where tokens are revoked, if it takes that.
    pub revocation: Option<Url>,
    /// Where it says who a user is, if it does.
    pub user_info: Option<Url>,
}

#[derive(Deserialize)]
struct Document {
    issuer: String,
    authorization_endpoint: Url,
    token_endpoint: Url,
    jwks_uri: Url,
    revocation_endpoint: Option<Url>,
    userinfo_endpoint: Option<Url>,
}

/// The errors after which the user must sign in again (RFC 6749 and OIDC Core).
const ENDED: [&str; 3] = ["invalid_grant", "interaction_required", "login_required"];

#[derive(Deserialize)]
struct Refusal {
    error: String,
    error_description: Option<String>,
}

impl IdpError {
    /// Why the provider refused a request for tokens, if `answer` says.
    #[must_use]
    pub fn refusal(answer: &[u8]) -> Option<Self> {
        let refusal: Refusal = serde_json::from_slice(answer).ok()?;
        let ended = ENDED.contains(&refusal.error.as_str());
        let why = refusal.error_description.unwrap_or(refusal.error);
        Some(if ended {
            Self::Ended(why)
        } else {
            Self::Refused(why)
        })
    }
}

impl Provider {
    /// Where the discovery document of `issuer` is.
    ///
    /// # Errors
    ///
    /// [`IdpError::Invalid`] when the issuer is no URL.
    pub fn document(issuer: &str) -> Result<Url, IdpError> {
        let issuer = issuer.trim_end_matches('/');
        let document = format!("{issuer}/.well-known/openid-configuration");
        Url::parse(&document).map_err(|error| IdpError::Invalid(error.to_string()))
    }

    /// Reads the discovery document of `issuer`. It must name that issuer, so a provider cannot
    /// stand in for another, and no endpoint may be plain http except on this computer.
    ///
    /// # Errors
    ///
    /// [`IdpError::Invalid`] for any other document.
    pub fn parse(document: &[u8], issuer: &str) -> Result<Self, IdpError> {
        let invalid = |problem: String| IdpError::Invalid(problem);
        let found: Document =
            serde_json::from_slice(document).map_err(|error| invalid(error.to_string()))?;
        if found.issuer != issuer {
            return Err(invalid(format!(
                "its issuer is `{}`, not `{issuer}`",
                found.issuer
            )));
        }
        let provider = Self {
            authorization: found.authorization_endpoint,
            token: found.token_endpoint,
            keys: found.jwks_uri,
            revocation: found.revocation_endpoint,
            user_info: found.userinfo_endpoint,
        };
        let endpoints = [&provider.authorization, &provider.token, &provider.keys];
        let more = provider.revocation.iter().chain(&provider.user_info);
        for endpoint in endpoints.into_iter().chain(more) {
            check_network(endpoint).map_err(|refusal| invalid(refusal.to_string()))?;
        }
        Ok(provider)
    }
}
