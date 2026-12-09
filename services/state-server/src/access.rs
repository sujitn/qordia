//! Who sends a request: the access token's signature, issuer and audience.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use qordia_adapter_http::{HttpFetch, verify};
use qordia_auth::{Bearer, Provider};
use qordia_core::{Clock, Limit, Timestamp, lock};
use qordia_runtime::Fetch;

use crate::refusal::Refusal;

/// How long the provider's keys are used before they are fetched again, as it may have revoked one.
const KEYS: Duration = Duration::from_hours(1);

/// The same for when they do not do, as the provider may have a new one.
const NEW_KEYS: Duration = Duration::from_mins(1);

/// What access tokens must be, and the keys that sign them.
pub(crate) struct Access {
    pub(crate) issuer: String,
    pub(crate) audience: String,
    pub(crate) fetch: HttpFetch,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) keys: Mutex<Keys>,
}

/// The provider's keys.
pub(crate) struct Keys {
    /// When they were last asked for.
    pub(crate) asked: Timestamp,
    /// A JWKS document, once it is there.
    pub(crate) document: Option<Arc<[u8]>>,
}

impl Access {
    /// Who sent `token`.
    pub(crate) async fn check(self: &Arc<Self>, token: &str) -> Result<Bearer, Refusal> {
        let claims = match verify(token, &self.keys(KEYS).await?) {
            Ok(claims) => claims,
            Err(_) => verify(token, &self.keys(NEW_KEYS).await?)?,
        };
        Ok(claims.bearer(&self.issuer, &self.audience, self.clock.now())?)
    }

    /// The provider's keys, fetched again if that was longer than `age` ago.
    async fn keys(self: &Arc<Self>, age: Duration) -> Result<Arc<[u8]>, Refusal> {
        if self.ask(age) {
            // A task of its own goes on when the client of this request does not.
            let _done = tokio::spawn(Arc::clone(self).renew_keys()).await;
        }
        let document = lock(&self.keys).document.clone();
        document.ok_or(Refusal::NoKeys)
    }

    /// Whether the caller should fetch the keys. Others go on with the old ones meanwhile, so bad
    /// tokens cannot flood the provider.
    fn ask(&self, age: Duration) -> bool {
        let now = self.clock.now();
        let mut keys = lock(&self.keys);
        let age = if keys.document.is_some() {
            age
        } else {
            NEW_KEYS
        };
        let ask = now.saturating_since(keys.asked) >= age;
        if ask {
            keys.asked = now;
        }
        ask
    }

    async fn renew_keys(self: Arc<Self>) {
        match self.fetch_keys().await {
            Ok(keys) => lock(&self.keys).document = Some(keys),
            Err(error) => tracing::warn!("no keys from the sign-in provider: {error}"),
        }
    }

    async fn fetch_keys(&self) -> Result<Arc<[u8]>, Box<dyn std::error::Error + Send + Sync>> {
        let max = Limit::ProviderBytes.max();
        let document = Provider::document(&self.issuer)?;
        let document = self.fetch.fetch(&document, max, None).await?.body;
        let provider = Provider::parse(&document, &self.issuer)?;
        let keys = self.fetch.fetch(&provider.keys, max, None).await?;
        Ok(keys.body.into())
    }
}
