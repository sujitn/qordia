//! HTTPS adapters: the `Fetch` port for manifests (M1), and the remote `StateStore` and
//! `IdpClient` from M4.
//!
//! Adapter crate: implements ports and holds no business rules. Which URLs may be loaded is
//! decided by `qordia_manifest::check_network`; this crate only applies it on every hop.
#![forbid(unsafe_code)]

use std::error::Error;
use std::time::Duration;

use qordia_core::Limit;
use qordia_manifest::{NetworkRefusal, check_network};
use qordia_runtime::{Fetch, FetchError, Fetched};
use reqwest::redirect::{Action, Attempt, Policy};
use url::Url;

/// How long one fetch may take, redirects and body included.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// How many causes of an error are spelled out.
const MAX_CAUSES: usize = 8;

/// `Fetch` over reqwest, with the OS's TLS stack and proxy settings.
#[derive(Debug, Clone)]
pub struct HttpFetch {
    client: reqwest::Client,
    timeout: Duration,
}

impl HttpFetch {
    /// A fetcher that gives up after `timeout`.
    ///
    /// # Errors
    ///
    /// [`FetchError::Failed`] when the TLS stack cannot be set up.
    pub fn new(timeout: Duration) -> Result<Self, FetchError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::custom(redirect))
            .timeout(timeout)
            .build()
            .map_err(|error| FetchError::Failed(error.to_string()))?;
        Ok(Self { client, timeout })
    }

    fn classify(&self, error: &reqwest::Error) -> FetchError {
        let refusal = causes(error).find_map(|cause| cause.downcast_ref::<NetworkRefusal>());
        if let Some(refusal) = refusal {
            return FetchError::NotAllowed(refusal.clone());
        }
        let described =
            causes(error).fold(error.to_string(), |text, cause| format!("{text}: {cause}"));
        if error.is_timeout() {
            FetchError::Timeout(self.timeout)
        } else if error.is_redirect() {
            FetchError::Redirect(described)
        } else {
            FetchError::Failed(described)
        }
    }
}

/// The causes of `error`, such as a TLS or redirect-policy failure, nearest first.
fn causes(error: &reqwest::Error) -> impl Iterator<Item = &(dyn Error + 'static)> {
    std::iter::successors(error.source(), |&cause| cause.source()).take(MAX_CAUSES)
}

/// Follows a redirect only to an allowed URL, and at most `Limit::Redirects` times.
fn redirect(attempt: Attempt<'_>) -> Action {
    let max = Limit::Redirects.max();
    // `previous` holds the original URL plus every redirect followed so far.
    if attempt.previous().len() > max {
        return attempt.error(format!("more than {max} redirects"));
    }
    match check_network(attempt.url()) {
        Ok(()) => attempt.follow(),
        Err(refusal) => attempt.error(refusal),
    }
}

impl Fetch for HttpFetch {
    async fn fetch(&self, url: &Url, max_bytes: usize) -> Result<Fetched, FetchError> {
        check_network(url)?;
        let mut response = self
            .client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| self.classify(&e))?;
        if !response.status().is_success() {
            return Err(FetchError::Status(response.status().as_u16()));
        }
        let declared = response
            .content_length()
            .and_then(|n| usize::try_from(n).ok());
        if declared.is_some_and(|n| n > max_bytes) {
            return Err(FetchError::TooLarge(max_bytes));
        }
        let final_url = response.url().clone();
        let mut body = Vec::with_capacity(declared.unwrap_or(0));
        // Bounded: the body grows by each chunk and stops past `max_bytes`; the client's
        // timeout ends a server that trickles.
        while let Some(chunk) = response.chunk().await.map_err(|e| self.classify(&e))? {
            if body.len().saturating_add(chunk.len()) > max_bytes {
                return Err(FetchError::TooLarge(max_bytes));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Fetched {
            url: final_url,
            body,
        })
    }
}
