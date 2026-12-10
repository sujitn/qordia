//! Servers on loopback ports that keep what they are sent.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::routing::post;
use tokio::net::TcpListener;
use url::Url;

/// What a server was sent: each request or connection's bytes, the `Authorization` of each, and
/// the path of each request.
#[derive(Clone, Default)]
pub(crate) struct Got {
    pub(crate) bodies: Arc<Mutex<Vec<Vec<u8>>>>,
    pub(crate) tokens: Arc<Mutex<Vec<String>>>,
    pub(crate) paths: Arc<Mutex<Vec<String>>>,
}

/// A listener on a loopback port, its port, and where a server on it keeps what it is sent.
pub(crate) async fn loopback() -> (TcpListener, u16, Got) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port, Got::default())
}

/// A server on a loopback port that takes posts to `path`, a route as axum writes them, and
/// what it was sent. It answers each with the next of `answers`, then 200.
pub(crate) async fn http_server(path: &'static str, answers: &'static [u16]) -> (Url, Got) {
    let (listener, port, got) = loopback().await;
    let (kept, next) = (got.clone(), Arc::new(AtomicUsize::new(0)));
    let take = post(
        move |uri: Uri, headers: HeaderMap, body: Bytes| async move {
            let token = headers
                .get("authorization")
                .map(|v| v.to_str().unwrap().to_owned());
            kept.tokens.lock().unwrap().extend(token);
            kept.paths.lock().unwrap().push(uri.path().to_owned());
            kept.bodies.lock().unwrap().push(body.to_vec());
            let answer = answers.get(next.fetch_add(1, Ordering::Relaxed));
            StatusCode::from_u16(answer.copied().unwrap_or(200)).unwrap()
        },
    );
    let router = Router::new().route(path, take);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap(),
        got,
    )
}
