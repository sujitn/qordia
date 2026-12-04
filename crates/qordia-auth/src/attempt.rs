//! One try at signing in: its secrets, the page the browser opens, and the redirect back.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qordia_core::Timestamp;
use qordia_manifest::{Auth, is_desk_id};
use secrecy::{ExposeSecret, SecretString};
use url::Url;

use crate::ports::{Entropy, ExchangeId, IdpError, NoEntropy};
use crate::scopes::joined;
use crate::secret::hash;

/// Has the provider say when the user signed in, which it need not otherwise. Seconds, and enough
/// for any sign-in.
const MAX_AGE: &str = "600";

/// One try at signing in.
#[derive(Debug)]
pub struct Attempt {
    /// The address the provider sends the browser back to.
    pub(crate) redirect: Url,
    pub(crate) secrets: Secrets,
    pub(crate) started: Timestamp,
    /// The request the attempt waits for, or `None` while the user is in the browser.
    pub(crate) waits_for: Option<ExchangeId>,
}

/// The random values of one sign-in, each 256 bits.
#[derive(Debug)]
pub struct Secrets {
    state: String,
    pub(crate) nonce: String,
    pub(crate) verifier: SecretString,
}

impl Secrets {
    /// New secrets. `desk`, the desk's id, goes in `state`, so a second runtime that a `qordia://`
    /// redirect starts knows which desk to hand it to.
    ///
    /// # Errors
    ///
    /// [`NoEntropy`] when the system has no randomness to give.
    pub fn new(desk: &str, entropy: &dyn Entropy) -> Result<Self, NoEntropy> {
        let random = || entropy.bytes().map(|bytes| URL_SAFE_NO_PAD.encode(bytes));
        Ok(Self {
            state: format!("{desk}.{}", random()?),
            nonce: random()?,
            verifier: random()?.into(),
        })
    }
}

impl Attempt {
    /// The page to sign in on, at the provider's `authorization` endpoint.
    pub(crate) fn page(&self, authorization: Url, auth: &Auth) -> Url {
        let mut page = authorization;
        page.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &auth.client_id)
            .append_pair("redirect_uri", self.redirect.as_str())
            .append_pair("scope", &joined(&auth.scopes))
            .append_pair("state", &self.secrets.state)
            .append_pair("nonce", &self.secrets.nonce)
            .append_pair(
                "code_challenge",
                &hash(self.secrets.verifier.expose_secret()),
            )
            .append_pair("code_challenge_method", "S256");
        if wants_credentials(auth) {
            page.query_pairs_mut()
                .append_pair("prompt", "login")
                .append_pair("max_age", MAX_AGE);
        }
        page
    }

    /// The code in `redirected`, where the browser came back to, or why there is none. `None`
    /// when the redirect is not this attempt's.
    pub(crate) fn code(&self, redirected: &Url) -> Option<Result<SecretString, IdpError>> {
        if field(redirected, "state")? != self.secrets.state {
            return None;
        }
        let refused = || {
            let error = field(redirected, "error_description");
            let error = error.or_else(|| field(redirected, "error"));
            IdpError::Refused(error.unwrap_or_else(|| "it gave no code".to_owned()))
        };
        let code = field(redirected, "code");
        Some(code.map(SecretString::from).ok_or_else(refused))
    }
}

/// Whether the user must show credentials, even if the browser is still signed in: the desk has a
/// limit on its sessions.
pub(crate) const fn wants_credentials(auth: &Auth) -> bool {
    auth.idle.is_some() || auth.longest.is_some()
}

/// The desk whose sign-in a `qordia://auth` link belongs to. Any web page can open such a link, so
/// it must look like a desk id.
#[must_use]
pub fn desk_of(redirected: &Url) -> Option<String> {
    let state = field(redirected, "state")?;
    let (desk, _) = state.rsplit_once('.')?;
    is_desk_id(desk).then(|| desk.to_owned())
}

/// The first query field called `name`.
pub(crate) fn field(url: &Url, name: &str) -> Option<String> {
    let mut fields = url.query_pairs();
    let found = fields.find(|(key, _)| key == name);
    found.map(|(_, value)| value.into_owned())
}
