//! `StateService` over HTTPS. The protocol is in `schemas/state-api.yaml`.

use std::sync::Mutex;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use qordia_auth::AccessToken;
use qordia_core::{Limit, describe, lock};
use qordia_manifest::check_network;
use qordia_runtime::StateService;
use qordia_types::state_v1::{Capabilities, DocumentKind, DocumentPage, StateDocument};
use qordia_workspace::{
    Etag, Expected, Key, Page, Place, PlatformId, StateStore, StoreError, Stored, encode,
    to_segment,
};
use reqwest::header::{CONTENT_TYPE, ETAG, IF_MATCH, IF_NONE_MATCH};
use reqwest::redirect::Policy;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use url::Url;

use crate::network::{Connections, Network};
use crate::read;

/// How long one request may take. A document can be large, and the connection slow.
const TIMEOUT: Duration = Duration::from_secs(60);

/// How long one stream of changes may last. A sync starts another, but only so long after the last
/// one, as a service may end each at once.
const STREAM: Duration = Duration::from_hours(1);
const STREAM_PAUSE: Duration = Duration::from_mins(1);

/// The state service at one URL.
#[derive(Debug)]
pub struct HttpStateService {
    client: Client,
    tasks: Handle,
    url: Url,
    stream: Mutex<Option<Stream>>,
}

/// A stream of changes, and the token it uses.
#[derive(Debug)]
struct Stream {
    task: JoinHandle<()>,
    started: Instant,
    token: AccessToken,
}

/// The service, for one user.
struct HttpStore {
    client: Client,
    tasks: Handle,
    url: Url,
    token: AccessToken,
}

impl HttpStateService {
    /// The service at `url`, reached on `network`. Its requests run on `tasks`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Denied`] for a URL that the access token may not go to, and
    /// [`StoreError::Unavailable`] when the client cannot be made.
    pub fn new(network: &Network, url: Url, tasks: Handle) -> Result<Self, StoreError> {
        check_network(&url).map_err(|refusal| StoreError::Denied(refusal.to_string()))?;
        // A redirect could take the access token elsewhere. A sync sends its requests back to
        // back, up to a request a document, and syncs come at least two seconds apart, so they
        // share a connection only within a sync. One kept longer may be closing at the service,
        // which fails the request. A failed write is not simply sent again, as it may have
        // landed: it is conditional, so the repeat would come back stale.
        let client = network
            .client(Policy::none(), TIMEOUT, Connections::Briefly, None)
            .map_err(|error| StoreError::unavailable(&error))?;
        Ok(Self {
            client,
            tasks,
            url,
            stream: Mutex::new(None),
        })
    }
}

impl StateService for HttpStateService {
    fn open(&self, token: AccessToken) -> Result<(Box<dyn StateStore>, Capabilities), StoreError> {
        let store = HttpStore {
            client: self.client.clone(),
            tasks: self.tasks.clone(),
            url: self.url.clone(),
            token,
        };
        let capabilities = store.get(endpoint(&self.url, &["capabilities"]))?;
        Ok((Box::new(store), capabilities))
    }

    fn watch(&self, desk: &PlatformId, token: &AccessToken, changed: SyncSender<()>) {
        let mut stream = lock(&self.stream);
        if let Some(old) = &*stream {
            let goes_on = !old.task.is_finished() || old.started.elapsed() < STREAM_PAUSE;
            if goes_on && old.token.expose() == token.expose() {
                return;
            }
            old.task.abort();
        }
        let url = endpoint(&self.url, &[&to_segment(desk.as_str()), "events"]);
        let request = self.client.get(url).bearer_auth(token.expose());
        let task = self.tasks.spawn(follow(request.timeout(STREAM), changed));
        *stream = Some(Stream {
            task,
            started: Instant::now(),
            token: token.clone(),
        });
    }

    fn stop(&self) {
        if let Some(stream) = lock(&self.stream).take() {
            stream.task.abort();
        }
    }
}

/// Tells `changed` of each event in the stream that `request` asks for.
async fn follow(request: RequestBuilder, changed: SyncSender<()>) {
    let mut stream = match request.send().await {
        Ok(stream) if stream.status().is_success() => stream,
        // The desk also looks for changes by itself, so it can do without.
        Ok(refusal) => return tracing::debug!(status = %refusal.status(), "no live updates"),
        Err(error) => return tracing::debug!(error = describe(&error), "no live updates"),
    };
    // What changed before the stream began is not in it.
    let _waits_already = changed.try_send(());
    while let Ok(Some(chunk)) = stream.chunk().await {
        // Comments only keep the connection open.
        let mut lines = chunk.split(|byte| *byte == b'\n').map(<[u8]>::trim_ascii);
        if lines.any(|line| !line.is_empty() && !line.starts_with(b":")) {
            let _waits_already = changed.try_send(());
        }
    }
}

impl HttpStore {
    /// Does one request. A refusal is an error, except that there is no document.
    fn send(&self, request: RequestBuilder) -> Result<Option<Answer>, StoreError> {
        let request = request.bearer_auth(self.token.expose());
        self.tasks.block_on(async {
            let response = request
                .send()
                .await
                .map_err(|error| StoreError::unavailable(&error))?;
            match response.status() {
                StatusCode::NOT_FOUND => return Ok(None),
                status => check(status)?,
            }
            Answer::of(response).await.map(Some)
        })
    }

    /// What is at `url`, which is always there.
    fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T, StoreError> {
        let answer = self.send(self.client.get(url))?.ok_or_else(missing)?;
        serde_json::from_slice(&answer.body).map_err(|error| StoreError::Invalid(error.to_string()))
    }

    fn document(
        &self,
        method: Method,
        place: &Place,
        key: &Key,
    ) -> Result<RequestBuilder, StoreError> {
        let (desk, scope, kind) = path(place)?;
        let key = to_segment(key.as_str());
        let path = [desk.as_str(), &scope, &kind, &key];
        Ok(self.client.request(method, endpoint(&self.url, &path)))
    }
}

/// The path of `place` in the protocol: its desk, scope and kind.
fn path(place: &Place) -> Result<(String, String, String), StoreError> {
    let (scope, kind) = place
        .synced()
        .ok_or_else(|| StoreError::Denied(format!("{place} never leaves this computer")))?;
    let kind = DocumentKind::from(kind).to_string();
    Ok((to_segment(place.desk.as_str()), scope.to_string(), kind))
}

fn endpoint(service: &Url, path: &[&str]) -> Url {
    let mut url = service.clone();
    if let Ok(mut segments) = url.path_segments_mut() {
        segments.pop_if_empty().push("v1").extend(path);
    }
    url
}

/// What a successful request came back with.
struct Answer {
    /// The document's, or why there is none.
    etag: Result<Etag, StoreError>,
    body: Vec<u8>,
}

impl Answer {
    async fn of(response: Response) -> Result<Self, StoreError> {
        let etag = response.headers().get(ETAG);
        let etag = etag.and_then(|etag| etag.to_str().ok());
        let none = || StoreError::Invalid("the answer has no ETag".to_owned());
        let etag = etag.map(|etag| Etag(etag.into())).ok_or_else(none);
        let body = read(response, Limit::DocumentBytes.max()).await;
        let body = body.map_err(|error| StoreError::unavailable(&error))?;
        let long = || StoreError::Invalid("the answer is too long".to_owned());
        Ok(Self {
            etag,
            body: body.ok_or_else(long)?,
        })
    }
}

/// Why a request with `status` failed, if it did.
fn check(status: StatusCode) -> Result<(), StoreError> {
    let why = || status.to_string();
    Err(match status {
        _ if status.is_success() => return Ok(()),
        StatusCode::UNAUTHORIZED => StoreError::Unauthenticated(why()),
        StatusCode::PRECONDITION_FAILED => StoreError::Stale,
        StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS => {
            StoreError::Unavailable(why())
        }
        _ if status.is_server_error() => StoreError::Unavailable(why()),
        _ => StoreError::Denied(why()),
    })
}

fn missing() -> StoreError {
    StoreError::Denied("there is no such place".to_owned())
}

impl StateStore for HttpStore {
    fn read(&self, place: &Place, key: &Key) -> Result<Option<Stored>, StoreError> {
        let answer = self.send(self.document(Method::GET, place, key)?)?;
        let stored = answer.map(|Answer { etag, body }| Stored::read(etag?, &body));
        stored.transpose()
    }

    fn write(
        &self,
        place: &Place,
        key: &Key,
        document: &StateDocument,
        expected: &Expected,
    ) -> Result<Etag, StoreError> {
        let request = self.document(Method::PUT, place, key)?;
        let request = match expected {
            Expected::Absent => request.header(IF_NONE_MATCH, "*"),
            Expected::Is(Etag(etag)) => request.header(IF_MATCH, &**etag),
        };
        let request = request.header(CONTENT_TYPE, "application/json");
        let answer = self.send(request.body(encode(document)?))?;
        answer.ok_or_else(missing)?.etag
    }

    fn remove(&self, place: &Place, key: &Key, expected: &Etag) -> Result<(), StoreError> {
        let request = self.document(Method::DELETE, place, key)?;
        let answer = self.send(request.header(IF_MATCH, &*expected.0))?;
        answer.map(drop).ok_or_else(missing)
    }

    fn list(&self, place: &Place, after: Option<&Key>) -> Result<Page, StoreError> {
        let (desk, scope, kind) = path(place)?;
        let mut url = endpoint(&self.url, &[&desk, &scope, &kind]);
        if let Some(after) = after {
            url.query_pairs_mut()
                .append_pair("after", &to_segment(after.as_str()));
        }
        let page: DocumentPage = self.get(url)?;
        let entry = |key: &str, etag: String| Ok((Key::stored(key)?, Etag(etag.into())));
        let entries = page.documents.into_iter().map(|it| entry(&it.key, it.etag));
        Ok(Page {
            entries: entries.collect::<Result<_, StoreError>>()?,
            next: page.next.as_deref().map(Key::stored).transpose()?,
        })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use qordia_workspace::SyncedKind;
    use qordia_workspace::fakes::place;
    use tokio::runtime::Runtime;

    use super::*;

    #[test]
    fn a_service_behind_a_proxy_out_of_reach_is_unavailable() {
        let tasks = Runtime::new().unwrap();
        let url = Url::parse("https://state.qordia.test/").unwrap();
        let service = HttpStateService::new(&Network::cut_off(), url, tasks.handle().clone());
        let opened = service.unwrap().open(AccessToken::new("a.b.c".to_owned()));
        let place = place(&PlatformId::parse("acme").unwrap(), SyncedKind::State);
        let key = Key::parse("app/a/b").unwrap();
        let failed = match opened {
            Ok((store, _)) => store.read(&place, &key).err(),
            Err(error) => Some(error),
        };
        assert!(
            matches!(failed, Some(StoreError::Unavailable(_))),
            "{failed:?}"
        );
    }
}
