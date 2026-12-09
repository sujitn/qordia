//! The state service client against a service on loopback.
#![cfg(test)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{ConnectInfo, State};
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse;
use qordia_adapter_http::{HttpStateService, Network};
use qordia_auth::AccessToken;
use qordia_runtime::StateService;
use qordia_workspace::fakes::place;
use qordia_workspace::{Key, PlatformId, SyncedKind};
use tokio::runtime::Runtime;
use url::Url;

/// Where each request came from.
type Peers = Arc<Mutex<Vec<SocketAddr>>>;

/// A service with no documents, and where each request to it came from.
fn service(tasks: &Runtime) -> (Url, Peers) {
    let listener = tasks.block_on(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let listener = listener.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let answer = |State(peers): State<Peers>,
                  ConnectInfo(peer): ConnectInfo<SocketAddr>,
                  uri: Uri| async move {
        peers.lock().unwrap().push(peer);
        if uri.path() == "/v1/capabilities" {
            r#"{ "id": "one", "live": false }"#.into_response()
        } else {
            // As the Node service refuses, with a body that says why.
            let why = r#"{ "code": "not_found", "message": "no such document" }"#;
            (StatusCode::NOT_FOUND, why).into_response()
        }
    };
    let peers = Peers::default();
    let app = Router::new().fallback(answer).with_state(peers.clone());
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    tasks.spawn(async { axum::serve(listener, app).await });
    (Url::parse(&url).unwrap(), peers)
}

#[test]
fn a_connection_serves_requests_sent_close_together_but_not_one_after_a_pause() {
    let tasks = Runtime::new().unwrap();
    let (url, peers) = service(&tasks);
    let network = Network::new(&[], &[]).unwrap();
    let service = HttpStateService::new(&network, url, tasks.handle().clone()).unwrap();
    let (store, _) = service.open(AccessToken::new("a.b.c".to_owned())).unwrap();
    let place = place(&PlatformId::parse("acme").unwrap(), SyncedKind::State);
    let key = Key::parse("app/a/b").unwrap();
    // Each pause lets the connection go back to the pool, which happens on another task.
    for pause in [50, 50, 1500] {
        std::thread::sleep(Duration::from_millis(pause));
        assert_eq!(store.read(&place, &key).unwrap(), None);
    }
    let peers = peers.lock().unwrap().clone();
    let [opened, read, again, later] = peers[..] else {
        panic!("{peers:?}")
    };
    let back_to_back = opened == read && read == again;
    assert!(back_to_back && again != later, "{peers:?}");
}
