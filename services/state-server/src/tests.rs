//! The desk's own client against the service.

use std::collections::BTreeMap;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch, HttpStateService};
use qordia_auth::AccessToken;
use qordia_core::fakes::FakeClock;
use qordia_core::{Clock, Limit, Timestamp};
use qordia_runtime::StateService;
use qordia_types::PlatformError;
use qordia_workspace::fakes::{MemoryStore, check_store, document, place};
use qordia_workspace::{Expected, Key, PlatformId, StateStore, StoreError, SyncedKind};
use serde::Deserialize;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use url::Url;

use crate::access::{Access, Keys};
use crate::api::router;

/// Keys of a provider and tokens it signed, in their three parts, made with Node.js. Nobody has the
/// private key.
#[derive(Deserialize)]
struct Signed {
    keys: Value,
    tokens: BTreeMap<String, [String; 3]>,
}

/// When the tokens were made. They last an hour.
const MADE: Timestamp = Timestamp::from_millis(1_796_385_600_000);

struct Service {
    tasks: Runtime,
    url: Url,
    clock: Arc<FakeClock>,
    tokens: BTreeMap<String, [String; 3]>,
}

impl Service {
    fn start() -> Self {
        let signed = include_str!("../tests/fixtures/access-tokens.json");
        let Signed { keys, tokens } = serde_json::from_str(signed).unwrap();
        let clock = Arc::new(FakeClock::new(MADE));
        let access = Access {
            issuer: "https://login.acme.example".to_owned(),
            audience: "state".to_owned(),
            fetch: HttpFetch::new(FETCH_TIMEOUT).unwrap(),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            keys: Mutex::new(Keys {
                // No test asks the provider.
                asked: Timestamp::from_millis(u64::MAX),
                document: Some(keys.to_string().into_bytes().into()),
            }),
        };
        let service = router("one".to_owned(), Arc::new(MemoryStore::new()), access);
        let tasks = Runtime::new().unwrap();
        let listener = tasks.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tasks.spawn(async { axum::serve(listener, service).await });
        Self {
            tasks,
            url: url.parse().unwrap(),
            clock,
            tokens,
        }
    }

    fn token(&self, name: &str) -> AccessToken {
        AccessToken::new(self.tokens[name].join("."))
    }

    fn client(&self) -> HttpStateService {
        HttpStateService::new(self.url.clone(), self.tasks.handle().clone()).unwrap()
    }

    fn open(&self, token: AccessToken) -> Result<Box<dyn StateStore>, StoreError> {
        let (store, capabilities) = self.client().open(token)?;
        assert_eq!((&*capabilities.id, capabilities.live), ("one", true));
        Ok(store)
    }

    /// What alice gets for `request`, such as `PUT team/state/a`: the status and the error code.
    fn refusal(&self, request: &str, header: &str, body: String) -> String {
        let (method, path) = request.split_once(' ').unwrap();
        let url = self.url.join(&format!("v1/trading/{path}")).unwrap();
        let request = reqwest::Client::new().request(method.parse().unwrap(), url);
        let (name, value) = header.split_once(": ").unwrap();
        let request = request.header(name, value).body(body);
        let request = request.bearer_auth(self.token("alice").expose());
        self.tasks.block_on(async {
            let answer = request.send().await.unwrap();
            let status = answer.status().as_u16();
            let error = answer.bytes().await.unwrap();
            let error: PlatformError = serde_json::from_slice(&error).unwrap();
            format!("{status} {}", error.code)
        })
    }
}

fn desk() -> PlatformId {
    PlatformId::parse("trading").unwrap()
}

#[test]
fn the_service_is_a_store_for_desks() {
    let service = Service::start();
    let store = service.open(service.token("alice")).unwrap();
    check_store(&*store, &desk()).unwrap();
}

#[test]
fn users_have_their_own_documents() {
    let service = Service::start();
    let [alice, bob] = ["alice", "bob"].map(|name| service.open(service.token(name)).unwrap());
    let (state, key) = (
        place(&desk(), SyncedKind::State),
        Key::parse("app/a/b").unwrap(),
    );
    let etag = alice
        .write(&state, &key, &document(1), &Expected::Absent)
        .unwrap();
    assert_eq!(bob.read(&state, &key).unwrap(), None);
    assert_eq!(bob.list(&state, None).unwrap().entries, []);
    bob.write(&state, &key, &document(2), &Expected::Absent)
        .unwrap();
    let stored = alice.read(&state, &key).unwrap().unwrap();
    assert_eq!((stored.document, stored.etag), (document(1), etag));
}

#[test]
fn only_a_good_token_gets_in() {
    let service = Service::start();
    let [header, claims, signature] = &service.tokens["alice"];
    let bobs = &service.tokens["bob"][1];
    let forged = AccessToken::new(format!("{header}.{bobs}.{signature}"));
    let unsigned = AccessToken::new(format!("{header}.{claims}."));
    let [other, another] = ["other audience", "other issuer"].map(|name| service.token(name));
    for token in [forged, unsigned, other, another] {
        let refused = service.open(token).err().unwrap();
        assert!(
            matches!(refused, StoreError::Unauthenticated(_)),
            "{refused}"
        );
    }
    let alice = service.open(service.token("alice")).unwrap();
    service.clock.advance(Duration::from_mins(61));
    let expired = alice.list(&place(&desk(), SyncedKind::State), None);
    assert!(matches!(expired, Err(StoreError::Unauthenticated(_))));
}

#[test]
fn requests_that_break_the_protocol_are_refused() {
    let service = Service::start();
    let document = serde_json::to_string(&document(1)).unwrap();
    let (new, old) = ("if-none-match: *", "if-match: \"1\"");
    for (request, header, refusal) in [
        ("PUT team/state/a", new, "403 permission_denied"),
        ("DELETE team/state/a", old, "403 permission_denied"),
        ("PUT user/state/a", "accept: *", "428 invalid_input"),
        ("DELETE user/state/a", new, "428 invalid_input"),
        ("PUT user/state/a", old, "412 conflict"),
        ("PUT user/state/%20", new, "400 invalid_input"),
        ("PUT user/sensitive/a", new, "400 invalid_input"),
        ("GET machine/state/a", "accept: *", "400 invalid_input"),
        ("GET user/state/a", "accept: *", "404 not_found"),
    ] {
        let got = service.refusal(request, header, document.clone());
        assert_eq!(got, refusal, "{request} {header}");
    }
    let put = |body| service.refusal("PUT user/state/a", new, body);
    assert_eq!(put("{}".to_owned()), "400 invalid_input");
    let long = "x".repeat(Limit::DocumentBytes.max() + 1);
    assert_eq!(put(long), "413 limit_exceeded");
}

#[test]
fn a_desk_hears_of_changes_to_its_users_documents() {
    let service = Service::start();
    let [alice, bob] = ["alice", "bob"].map(|name| service.open(service.token(name)).unwrap());
    let client = service.client();
    let (sender, changes) = sync_channel(1);
    client.watch(&desk(), &service.token("alice"), sender);
    let soon = Duration::from_secs(10);
    changes.recv_timeout(soon).unwrap();
    let (state, key) = (place(&desk(), SyncedKind::State), Key::parse("a").unwrap());
    bob.write(&state, &key, &document(1), &Expected::Absent)
        .unwrap();
    changes
        .recv_timeout(Duration::from_millis(300))
        .unwrap_err();
    let etag = alice
        .write(&state, &key, &document(1), &Expected::Absent)
        .unwrap();
    changes.recv_timeout(soon).unwrap();
    alice.remove(&state, &key, &etag).unwrap();
    changes.recv_timeout(soon).unwrap();
}
