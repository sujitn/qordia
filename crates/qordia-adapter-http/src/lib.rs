//! HTTPS adapters: `Fetch` for manifests, `IdpClient` and `Browser` for signing in, and
//! `StateService` for synced state.
//!
//! Adapter crate: implements ports and holds no business rules. Which URLs may be loaded is
//! decided by `qordia_manifest::check_network`; this crate only applies it on every hop.
#![forbid(unsafe_code)]

mod browser;
mod idp;
mod state;
mod token;

use std::sync::mpsc::SyncSender;
use std::time::Duration;

use qordia_auth::Report;
use qordia_core::{Limit, causes, describe};
use qordia_manifest::{NetworkRefusal, check_network};
use qordia_runtime::{Fetch, FetchError, Fetched};
use reqwest::redirect::{Action, Attempt, Policy};
use url::Url;

pub use browser::SystemBrowser;
pub use idp::HttpIdp;
pub use state::HttpStateService;
pub use token::verify;

/// How long one fetch may take, redirects and body included, unless its body may be large: see
/// [`HttpFetch::new`].
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// The slowest link a desk is expected to work over, in bytes a second (2 Mbit/s).
const SLOWEST_LINK: u64 = 256 * 1024;

/// `Fetch` over reqwest, with the OS's TLS stack and proxy settings.
#[derive(Debug, Clone)]
pub struct HttpFetch {
    client: reqwest::Client,
    timeout: Duration,
}

impl HttpFetch {
    /// A fetcher that gives up after `timeout`; or, for a fetch that may read more than the
    /// slowest link carries in that time, such as a module's `.tgz`, once it would have read all
    /// of it at that speed. Either way, a server that does not connect, or stops sending, for
    /// `timeout` fails it.
    ///
    /// # Errors
    ///
    /// [`FetchError::Failed`] when the TLS stack cannot be set up.
    pub fn new(timeout: Duration) -> Result<Self, FetchError> {
        let client = client(Policy::custom(redirect), timeout, Connections::Kept)
            .map_err(|error| FetchError::Failed(error.to_string()))?;
        Ok(Self { client, timeout })
    }

    /// How long a fetch that reads at most `max_bytes` may take.
    fn allowed(&self, max_bytes: usize) -> Duration {
        let bytes = u64::try_from(max_bytes).unwrap_or(u64::MAX);
        self.timeout.max(Duration::from_secs(bytes / SLOWEST_LINK))
    }
}

/// What a failed fetch that was `allowed` its time says.
fn classify(error: &reqwest::Error, allowed: Duration) -> FetchError {
    let refusal = causes(error).find_map(|cause| cause.downcast_ref::<NetworkRefusal>());
    if let Some(refusal) = refusal {
        return FetchError::NotAllowed(refusal.clone());
    }
    if error.is_timeout() {
        FetchError::Timeout(allowed)
    } else if error.is_redirect() {
        FetchError::Redirect(describe(error))
    } else {
        FetchError::Failed(describe(error))
    }
}

/// How long a client keeps a connection open for its next request to the same server.
#[derive(Clone, Copy)]
enum Connections {
    Kept,
    /// For [`BRIEFLY`]: requests sent back to back share one, but none goes out on one that has
    /// idled long enough for the server to be closing it.
    Briefly,
    EachRequest,
}

/// Well short of the 5 s a Node server keeps an idle connection open.
const BRIEFLY: Duration = Duration::from_secs(1);

/// Every client of the desk is made here, so they all use the same TLS and proxy settings.
fn client(
    redirects: Policy,
    timeout: Duration,
    connections: Connections,
) -> reqwest::Result<reqwest::Client> {
    let client = reqwest::Client::builder().redirect(redirects);
    let client = match connections {
        Connections::Kept => client,
        Connections::Briefly => client.pool_idle_timeout(BRIEFLY),
        Connections::EachRequest => client.pool_max_idle_per_host(0),
    };
    // A client's total time may be longer for one request: these still end a server that stalls.
    client
        .timeout(timeout)
        .connect_timeout(timeout)
        .read_timeout(timeout)
        .build()
}

/// The body of `response`, or `None` if it is longer than `max_bytes`. The client's timeout ends a
/// server that trickles.
async fn read(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, reqwest::Error> {
    let declared = response.content_length();
    let declared = declared.and_then(|n| usize::try_from(n).ok());
    if declared.is_some_and(|n| n > max_bytes) {
        return Ok(None);
    }
    let mut body = Vec::with_capacity(declared.unwrap_or(0));
    while let Some(chunk) = response.chunk().await? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Ok(None);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Some(body))
}

/// Passes `report` on to the runtime.
fn tell(reports: &SyncSender<Report>, report: Report) {
    if let Err(error) = reports.try_send(report) {
        tracing::warn!(%error, "the runtime misses news of a sign-in");
    }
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
        let allowed = self.allowed(max_bytes);
        let response = self
            .client
            .get(url.clone())
            .timeout(allowed)
            .send()
            .await
            .map_err(|e| classify(&e, allowed))?;
        if !response.status().is_success() {
            return Err(FetchError::Status(response.status().as_u16()));
        }
        let final_url = response.url().clone();
        let body = read(response, max_bytes).await;
        let body = body.map_err(|error| classify(&error, allowed))?;
        let body = body.ok_or(FetchError::TooLarge(max_bytes))?;
        Ok(Fetched {
            url: final_url,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_body_is_given_the_time_the_slowest_link_needs() {
        let fetch = HttpFetch::new(FETCH_TIMEOUT).unwrap();
        assert_eq!(fetch.allowed(Limit::ManifestBytes.max()), FETCH_TIMEOUT);
        assert_eq!(
            fetch.allowed(Limit::ModuleBytes.max()),
            Duration::from_secs(128)
        );
    }
}
