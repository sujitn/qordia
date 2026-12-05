//! The protocol in `schemas/state-api.yaml`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::stream::unfold;
use qordia_core::{Limit, lock};
use qordia_types::state_v1::{
    Capabilities, DocumentChanged, DocumentEntry, DocumentPage, StateDocument,
};
use qordia_workspace::{
    Etag, Expected, Key, Owner, Place, PlatformId, StateStore, StoreError, UserKey, put,
};
use serde::Deserialize;
use tokio::sync::broadcast::{Receiver, Sender};
use tokio::time::{Instant, timeout_at};

use crate::access::Access;
use crate::refusal::Refusal;

/// How long one stream of changes lasts at most.
const STREAM: Duration = Duration::from_hours(1);

/// How many changes a stream may be behind. One that is further behind ends.
const BEHIND: usize = 64;

struct Service {
    /// Names the documents in `store`.
    id: String,
    store: Arc<dyn StateStore>,
    access: Arc<Access>,
    /// Who listens for changes to the documents of one user on one desk.
    listeners: Mutex<HashMap<(PlatformId, Owner), Sender<DocumentChanged>>>,
}

type Shared = State<Arc<Service>>;

/// The service for the documents in `store`, which are named `id`.
pub(crate) fn router(id: String, store: Arc<dyn StateStore>, access: Access) -> Router {
    let service = Service {
        id,
        store,
        access: Arc::new(access),
        listeners: Mutex::default(),
    };
    let document = get(read).put(write).delete(remove);
    Router::new()
        .route("/v1/capabilities", get(capabilities))
        .route("/v1/{desk}/events", get(events))
        .route("/v1/{desk}/{scope}/{kind}", get(list))
        .route("/v1/{desk}/{scope}/{kind}/{key}", document)
        .with_state(Arc::new(service))
}

impl Service {
    /// Does `work` on the store, which blocks.
    async fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn StateStore) -> Result<T, Refusal> + Send + 'static,
    ) -> Result<T, Refusal> {
        let store = Arc::clone(&self.store);
        let done = tokio::task::spawn_blocking(move || work(&*store)).await;
        done.map_err(|error| StoreError::unavailable(&error))?
    }

    /// Changes to the documents of `mine`, from now on.
    fn listen(&self, mine: (PlatformId, Owner)) -> Receiver<DocumentChanged> {
        let mut listeners = lock(&self.listeners);
        listeners.retain(|_, sender| sender.receiver_count() > 0);
        let sender = listeners.entry(mine);
        sender.or_insert_with(|| Sender::new(BEHIND)).subscribe()
    }

    /// Tells the other desks of the user whose documents in `place` changed.
    fn changed(&self, place: Place) {
        let change = place.synced().map(|(scope, kind)| DocumentChanged {
            kind: kind.name().to_owned(),
            scope: scope.to_owned(),
        });
        let listeners = lock(&self.listeners);
        let sender = listeners.get(&(place.desk, place.owner));
        if let (Some(sender), Some(change)) = (sender, change) {
            let _nobody_listens = sender.send(change);
        }
    }
}

/// Who sent a request, by their access token.
struct User {
    key: UserKey,
    /// How much longer the token is good.
    lasts: Duration,
}

impl FromRequestParts<Arc<Service>> for User {
    type Rejection = Refusal;

    async fn from_request_parts(
        parts: &mut Parts,
        service: &Arc<Service>,
    ) -> Result<Self, Refusal> {
        let token = parts.headers.get(header::AUTHORIZATION);
        let token = token.and_then(|token| token.to_str().ok()?.strip_prefix("Bearer "));
        let access = &service.access;
        let bearer = access.check(token.ok_or(Refusal::NoToken)?).await?;
        Ok(Self {
            key: UserKey::of(&access.issuer, &bearer.user),
            lasts: bearer.lasts,
        })
    }
}

impl User {
    /// The place at a path.
    fn place(self, desk: &str, scope: &str, kind: &str) -> Result<Place, Refusal> {
        let place = Place::at(PlatformId::parse(desk)?, self.key, scope, kind);
        place.ok_or(Refusal::NoPlace)
    }
}

async fn capabilities(State(service): Shared, _: User) -> Json<Capabilities> {
    let id = service.id.clone();
    Json(Capabilities { id, live: true })
}

#[derive(Deserialize)]
struct After {
    after: Option<String>,
}

async fn list(
    State(service): Shared,
    user: User,
    Path([desk, scope, kind]): Path<[String; 3]>,
    Query(After { after }): Query<After>,
) -> Result<Json<DocumentPage>, Refusal> {
    let place = user.place(&desk, &scope, &kind)?;
    let after = after.as_deref().map(Key::parse).transpose()?;
    let page = service.with(move |store| Ok(store.list(&place, after.as_ref())?));
    let page = page.await?;
    let entry = |(key, etag): (Key, Etag)| DocumentEntry {
        etag: quoted(&etag),
        key: key.to_string(),
    };
    Ok(Json(DocumentPage {
        documents: page.entries.into_iter().map(entry).collect(),
        next: page.next.map(|key| key.to_string()),
    }))
}

async fn read(
    State(service): Shared,
    user: User,
    Path([desk, scope, kind, key]): Path<[String; 4]>,
) -> Result<Response, Refusal> {
    let (place, key) = (user.place(&desk, &scope, &kind)?, Key::parse(&key)?);
    let answer = service.with(move |store| {
        let stored = store.read(&place, &key)?.ok_or(Refusal::NotFound)?;
        let etag = [(header::ETAG, quoted(&stored.etag))];
        Ok((etag, Json(stored.document)).into_response())
    });
    answer.await
}

async fn write(
    State(service): Shared,
    user: User,
    Path([desk, scope, kind, key]): Path<[String; 4]>,
    headers: HeaderMap,
    body: Body,
) -> Result<impl IntoResponse, Refusal> {
    let (place, key) = (user.place(&desk, &scope, &kind)?, Key::parse(&key)?);
    place.check_writable()?;
    let expected = expected(&headers)?;
    let body = to_bytes(body, Limit::DocumentBytes.max()).await;
    let body = body.map_err(|_| Refusal::TooLong)?;
    let at = place.clone();
    let etag = service.with(move |store| {
        let document = Json::<StateDocument>::from_bytes(&body);
        let Json(document) = document.map_err(|error| Refusal::Body(error.body_text()))?;
        Ok(put(store, &at, &key, &document, &expected)?)
    });
    let etag = quoted(&etag.await?);
    service.changed(place);
    Ok((StatusCode::NO_CONTENT, [(header::ETAG, etag)]))
}

async fn remove(
    State(service): Shared,
    user: User,
    Path([desk, scope, kind, key]): Path<[String; 4]>,
    headers: HeaderMap,
) -> Result<StatusCode, Refusal> {
    let (place, key) = (user.place(&desk, &scope, &kind)?, Key::parse(&key)?);
    place.check_writable()?;
    let Expected::Is(etag) = expected(&headers)? else {
        return Err(Refusal::Unconditional);
    };
    let at = place.clone();
    let removed = service.with(move |store| Ok(store.remove(&at, &key, &etag)?));
    removed.await?;
    service.changed(place);
    Ok(StatusCode::NO_CONTENT)
}

/// An event for each change to the user's documents. The team's never change here. The stream ends
/// with the token, or when it is too far behind.
async fn events(
    State(service): Shared,
    user: User,
    Path(desk): Path<String>,
) -> Result<impl IntoResponse, Refusal> {
    let ends = Instant::now() + user.lasts.min(STREAM);
    let changes = service.listen((PlatformId::parse(&desk)?, Owner::User(user.key)));
    let events = unfold(changes, move |mut changes| async move {
        let change = timeout_at(ends, changes.recv()).await.ok()?.ok()?;
        Some((Event::default().json_data(change), changes))
    });
    Ok(Sse::new(events).keep_alive(KeepAlive::default()))
}

fn quoted(Etag(etag): &Etag) -> String {
    format!("\"{etag}\"")
}

/// What a request says is at its key.
fn expected(headers: &HeaderMap) -> Result<Expected, Refusal> {
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    if header(header::IF_NONE_MATCH) == Some("*") {
        return Ok(Expected::Absent);
    }
    let etag = header(header::IF_MATCH).ok_or(Refusal::Unconditional)?;
    Ok(Expected::Is(Etag(etag.trim_matches('"').into())))
}
