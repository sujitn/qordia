//! Audit records posted over HTTPS: as OTLP logs, as a Splunk HTTP Event Collector's events, or
//! as lines of JSON.

use core::time::Duration;
use std::sync::Arc;

use qordia_audit::Sealed;
use qordia_auth::SecretStore;
use qordia_core::describe;
use reqwest::header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use url::Url;

use super::queue::{Destination, Queued, Refused};
use super::{SILENCE, formats};
use crate::endpoint::Token;
use crate::network::{Connections, Network};
use crate::otlp::PROTOBUF;
use crate::{authorized, under};

/// The longest a place may take to take a batch.
const POST_TIMEOUT: Duration = Duration::from_secs(10);

/// What a batch is posted as.
#[derive(Clone, Copy, Debug)]
pub(super) enum Format {
    Otlp,
    Splunk,
    Lines,
}

impl Format {
    /// The body and its content type.
    fn encode(self, batch: &[Sealed]) -> (Vec<u8>, &'static str) {
        match self {
            Self::Otlp => (formats::otlp_logs(batch), PROTOBUF),
            Self::Splunk => (formats::splunk(batch), "application/json"),
            Self::Lines => (formats::lines(batch), "application/x-ndjson"),
        }
    }

    /// Where under the URL that policy gives the batches go.
    const fn path(self) -> &'static [&'static str] {
        match self {
            Self::Otlp => &["v1", "logs"],
            Self::Splunk => &["services", "collector", "event"],
            Self::Lines => &[],
        }
    }

    /// The scheme a token alone is sent after.
    const fn scheme(self) -> &'static str {
        match self {
            Self::Splunk => "Splunk",
            Self::Otlp | Self::Lines => "Bearer",
        }
    }
}

/// A sink that posts as `format` under `base`, over `network`, with the token `secrets` keep for
/// its origin. `None` if `network` cannot make a client.
pub(super) fn spawn(
    network: &Network,
    base: &Url,
    format: Format,
    secrets: Option<Arc<dyn SecretStore>>,
) -> Option<Queued> {
    let name = format!("{format:?} {}", base.origin().ascii_serialization());
    let client = network.client(
        Policy::none(),
        POST_TIMEOUT,
        Connections::Kept,
        Some(SILENCE),
    );
    let client = client
        .inspect_err(|error| tracing::error!(%error, place = name, "cannot send audit records"))
        .ok()?;
    let url = under(base, format.path().iter().copied());
    let token = Token::new(&url, format.scheme(), secrets);
    let post = Post {
        client,
        url,
        format,
        token,
    };
    Some(Queued::spawn(name, post))
}

/// A place that audit records are posted to.
struct Post {
    client: Client,
    url: Url,
    format: Format,
    token: Token,
}

impl Destination for Post {
    async fn deliver(&mut self, batch: &[Sealed]) -> Result<(), Refused> {
        let (body, kind) = self.format.encode(batch);
        let mut request = self.client.post(self.url.clone());
        if let Some(authorization) = self.token.authorization() {
            request = authorized(request, authorization)
                .ok_or_else(|| Refused::Never("its token holds what no header may".to_owned()))?;
        }
        let request = request.header(CONTENT_TYPE, kind).body(body);
        let response = request.send().await;
        // Without the URL, whose query may hold a key.
        let response = response.map_err(|error| Refused::again(describe(&error.without_url())))?;
        answered(response.status(), response.headers())
    }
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
