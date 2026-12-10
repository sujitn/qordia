//! Batches posted over HTTPS: audit records as OTLP logs, as a Splunk HTTP Event Collector's
//! events or as lines of JSON, spans as OTLP traces, and metrics as OTLP metrics.

use core::time::Duration;
use std::sync::Arc;

use qordia_auth::SecretStore;
use qordia_core::describe;
use reqwest::header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use url::Url;

use crate::SILENCE;
use crate::endpoint::Token;
use crate::network::{Connections, Network};
use crate::queue::{Destination, Queued, Refused};
use crate::{authorized, under};

/// The longest a place may take to take a batch.
const POST_TIMEOUT: Duration = Duration::from_secs(10);

/// What a kind of batch is posted as.
pub(crate) struct Posting<T> {
    /// The kind of place, as logs name it, such as `OTLP`.
    pub(crate) kind: &'static str,
    /// What it sends, as logs name it, such as `audit records`.
    pub(crate) what: &'static str,
    /// Where under the URL that policy gives the batches go.
    pub(crate) path: &'static [&'static str],
    /// The scheme a token alone is sent after.
    pub(crate) scheme: &'static str,
    /// The content type of a batch.
    pub(crate) content_type: &'static str,
    /// The body of a batch.
    pub(crate) encode: fn(&[T]) -> Vec<u8>,
}

/// A queue whose batches a thread of its own posts as `posting` says, under `base`, over
/// `network`, with the token `secrets` keep for its origin. `None` if `network` cannot make a
/// client.
pub(crate) fn spawn<T: Send + Sync + 'static>(
    network: &Network,
    base: &Url,
    posting: &'static Posting<T>,
    secrets: Option<Arc<dyn SecretStore>>,
) -> Option<Queued<T>> {
    let name = format!("{} {}", posting.kind, base.origin().ascii_serialization());
    let client = network.client(
        Policy::none(),
        POST_TIMEOUT,
        Connections::Kept,
        Some(SILENCE),
    );
    let what = posting.what;
    let client = client
        .inspect_err(|error| tracing::error!(%error, place = name, "cannot send {what}"))
        .ok()?;
    let url = under(base, posting.path.iter().copied());
    let token = Token::new(&url, posting.scheme, secrets);
    let post = Post {
        client,
        url,
        posting,
        token,
    };
    Some(Queued::spawn(name, what, post))
}

/// A place that batches are posted to.
struct Post<T: 'static> {
    client: Client,
    url: Url,
    posting: &'static Posting<T>,
    token: Token,
}

impl<T: Send + Sync + 'static> Destination<T> for Post<T> {
    async fn deliver(&mut self, batch: &[T]) -> Result<(), Refused> {
        let body = (self.posting.encode)(batch);
        let request = self.client.post(self.url.clone());
        let request = request
            .header(CONTENT_TYPE, self.posting.content_type)
            .body(body);
        let response = sent(request, &self.token).await?;
        answered(response.status(), response.headers())
    }
}

/// Sends `request`, with the token `token` gives if there is one, and gives the answer. Refused
/// for good when the token cannot go in a header, and again when the place cannot be reached.
pub(crate) async fn sent(request: RequestBuilder, token: &Token) -> Result<Response, Refused> {
    let mut request = request;
    if let Some(authorization) = token.authorization() {
        request = authorized(request, authorization)
            .ok_or_else(|| Refused::Never("its token holds what no header may".to_owned()))?;
    }
    let response = request.send().await;
    // Without the URL, whose query may hold a key.
    response.map_err(|error| Refused::again(describe(&error.without_url())))
}

/// Whether the place took the batch, by its answer `status` with `headers`.
fn answered(status: StatusCode, headers: &HeaderMap) -> Result<(), Refused> {
    if status.is_success() {
        return Ok(());
    }
    let reason = format!("it answered {status}");
    match status.as_u16() {
        408 | 429 | 502 | 503 | 504 => Err(Refused::Again {
            reason,
            after: retry_after(headers),
        }),
        _ => Err(Refused::Never(reason)),
    }
}

/// The wait `Retry-After` asks for, in seconds. A date counts as no answer.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use reqwest::header::HeaderValue;

    use super::*;

    #[test]
    fn a_busy_place_is_tried_again_after_what_it_asks() {
        let mut headers = HeaderMap::new();
        headers.insert(RETRY_AFTER, HeaderValue::from_static("7"));
        let busy = answered(StatusCode::SERVICE_UNAVAILABLE, &headers);
        let reason = "it answered 503 Service Unavailable".to_owned();
        let after = Some(Duration::from_secs(7));
        assert_eq!(busy, Err(Refused::Again { reason, after }));
        let date = HeaderValue::from_static("Wed, 21 Oct 2026 07:28:00 GMT");
        headers.insert(RETRY_AFTER, date);
        assert!(matches!(
            answered(StatusCode::TOO_MANY_REQUESTS, &headers),
            Err(Refused::Again { after: None, .. })
        ));
    }

    #[test]
    fn a_place_that_refuses_is_not_tried_again() {
        let none = HeaderMap::new();
        assert_eq!(answered(StatusCode::OK, &none), Ok(()));
        for status in [
            StatusCode::UNAUTHORIZED,
            StatusCode::BAD_REQUEST,
            StatusCode::NOT_FOUND,
        ] {
            assert!(
                matches!(answered(status, &none), Err(Refused::Never(_))),
                "{status}"
            );
        }
    }
}
