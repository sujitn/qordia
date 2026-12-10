//! HTTPS adapters: `Fetch` for manifests, `IdpClient` and `Browser` for signing in,
//! `StateService` for synced state, and `AuditSink`s for the places audit records go.
//!
//! Adapter crate: implements ports and holds no business rules. Which URLs may be loaded is
//! decided by `qordia_manifest::check_network`; this crate only applies it on every hop.
#![forbid(unsafe_code)]

mod audit;
mod browser;
mod crashes;
mod endpoint;
mod idp;
mod metrics;
mod network;
mod otlp;
mod post;
mod queue;
mod state;
mod telemetry;
mod token;

use std::sync::mpsc::SyncSender;
use std::time::Duration;

use network::Connections;
use qordia_auth::{ExposeSecret as _, Report, SecretString};
use qordia_core::{Limit, causes, describe};
use qordia_manifest::{NetworkRefusal, check_network};
use qordia_runtime::{Fetch, FetchError, Fetched};
use reqwest::RequestBuilder;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::redirect::{Action, Attempt, Policy};
use url::Url;

pub use audit::audit_sinks;
pub use browser::SystemBrowser;
pub use crashes::{CrashReporter, crash_reporter};
pub use idp::HttpIdp;
pub use metrics::{Exporting, Readings, metrics_exporter};
pub use network::{Network, NetworkError};
pub use state::HttpStateService;
pub use telemetry::telemetry_exporter;
pub use token::verify;

/// The longest a place that audit records or spans go to may take to connect, or to answer at all.
const SILENCE: Duration = Duration::from_secs(5);

/// How long one fetch may take, redirects and body included, unless its body may be large: see
/// [`HttpFetch::new`].
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// The slowest link a desk is expected to work over, in bytes a second (2 Mbit/s).
const SLOWEST_LINK: u64 = 256 * 1024;

/// `Fetch` over HTTPS, on the desk's [`Network`].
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
    /// [`FetchError::Failed`] when the client cannot be made.
    pub fn new(network: &Network, timeout: Duration) -> Result<Self, FetchError> {
        // One fetch may be given longer than `timeout`: these still end a server that stalls.
        let client = network
            .client(
                Policy::custom(redirect),
                timeout,
                Connections::Kept,
                Some(timeout),
            )
            .map_err(|error| FetchError::Failed(error.to_string()))?;
        Ok(Self { client, timeout })
    }
}

/// How long a request that carries at most `bytes` may take, if a small one may take `timeout`:
/// as long as the slowest link takes to carry them, if that is longer.
fn allowed(timeout: Duration, bytes: usize) -> Duration {
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    timeout.max(Duration::from_secs(bytes / SLOWEST_LINK))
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
    async fn fetch(
        &self,
        url: &Url,
        max_bytes: usize,
        authorization: Option<&SecretString>,
    ) -> Result<Fetched, FetchError> {
        check_network(url)?;
        let allowed = allowed(self.timeout, max_bytes);
        let mut request = self.client.get(url.clone()).timeout(allowed);
        if let Some(authorization) = authorization {
            // reqwest drops it on a redirect to another origin.
            request = authorized(request, authorization).ok_or_else(|| {
                FetchError::Failed("the credentials hold what no header may".to_owned())
            })?;
        }
        let response = request.send().await.map_err(|e| classify(&e, allowed))?;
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

/// `base` with `segments` after its path, whether it ends in a slash or not, as a service's API
/// goes under the URL it is given. With no segments, `base` as it is.
fn under<'a>(base: &Url, segments: impl IntoIterator<Item = &'a str>) -> Url {
    let mut segments = segments.into_iter().peekable();
    let mut url = base.clone();
    if segments.peek().is_some()
        && let Ok(mut path) = url.path_segments_mut()
    {
        path.pop_if_empty().extend(segments);
    }
    url
}

/// `request`, sending `authorization`, which reqwest never shows. `None` when it holds what no
/// header may.
fn authorized(request: RequestBuilder, authorization: &SecretString) -> Option<RequestBuilder> {
    let mut value = HeaderValue::from_str(authorization.expose_secret()).ok()?;
    value.set_sensitive(true);
    Some(request.header(AUTHORIZATION, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_goes_under_a_url_whatever_its_slashes() {
        let cases = [
            (
                "https://otel.acme.example:4318",
                "https://otel.acme.example:4318/v1/logs",
            ),
            (
                "https://otel.acme.example/otlp/",
                "https://otel.acme.example/otlp/v1/logs",
            ),
            (
                "https://otel.acme.example/otlp",
                "https://otel.acme.example/otlp/v1/logs",
            ),
        ];
        for (base, url) in cases {
            let base = Url::parse(base).unwrap();
            assert_eq!(under(&base, ["v1", "logs"]).as_str(), url);
        }
        let lines = Url::parse("https://audit.acme.example/in/?team=desk").unwrap();
        assert_eq!(under(&lines, []), lines);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_server_behind_a_proxy_out_of_reach_cannot_be_reached() {
        let fetch = HttpFetch::new(&Network::cut_off(), FETCH_TIMEOUT).unwrap();
        let url = Url::parse("https://modules.qordia.test/a.json").unwrap();
        let error = fetch.fetch(&url, 1024, None).await.unwrap_err();
        assert!(matches!(error, FetchError::Failed(_)), "{error:?}");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn loopback_is_reached_directly() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let fetch = HttpFetch::new(&Network::cut_off(), FETCH_TIMEOUT).unwrap();
        let url = Url::parse(&format!("https://127.0.0.1:{port}/a.json")).unwrap();
        let fetching = tokio::spawn(async move { fetch.fetch(&url, 1024, None).await });
        let reached = tokio::time::timeout(Duration::from_secs(10), listener.accept()).await;
        assert!(reached.is_ok_and(|accepted| accepted.is_ok()));
        fetching.abort();
    }

    #[test]
    fn a_large_body_is_given_the_time_the_slowest_link_needs() {
        let small = allowed(FETCH_TIMEOUT, Limit::ManifestBytes.max());
        assert_eq!(small, FETCH_TIMEOUT);
        let large = allowed(FETCH_TIMEOUT, Limit::ModuleBytes.max());
        assert_eq!(large, Duration::from_secs(128));
    }
}
