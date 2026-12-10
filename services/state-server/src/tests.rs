//! The desk's own client against the service.

use std::collections::BTreeMap;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use qordia_adapter_http::{FETCH_TIMEOUT, HttpFetch, HttpStateService, Network};
use qordia_auth::AccessToken;
use qordia_core::fakes::FakeClock;
use qordia_core::{Clock, Limit, Timestamp};
use qordia_runtime::StateService;
use qordia_types::PlatformError;
use qordia_types::audit_event_v1::{AuditRecord, AuditServiceName, AuditType};
use qordia_types::state_v1::{DocumentKind, DocumentScope, StateDocument};
use qordia_workspace::fakes::{MemoryStore, check_store, document, place};
use qordia_workspace::{Expected, Key, PlatformId, StateStore, StoreError, SyncedKind, to_segment};
use serde::Deserialize;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use url::Url;

use crate::access::{Access, Keys};
use crate::api::router;
use crate::audit::Records;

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
    /// The audit records it wrote.
    records: Arc<Mutex<Vec<AuditRecord>>>,
}

impl Service {
    fn start() -> Self {
        let signed = include_str!("../tests/fixtures/access-tokens.json");
        let Signed { keys, tokens } = serde_json::from_str(signed).unwrap();
        let clock = Arc::new(FakeClock::new(MADE));
        let access = Access {
            issuer: "https://login.acme.example".to_owned(),
            audience: "state".to_owned(),
            fetch: HttpFetch::new(&Network::new(&[], &[]).unwrap(), FETCH_TIMEOUT).unwrap(),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            keys: Mutex::new(Keys {
                // No test asks the provider.
                asked: Timestamp::from_millis(u64::MAX),
                document: Some(keys.to_string().into_bytes().into()),
            }),
        };
        let records = Arc::new(Mutex::new(Vec::new()));
        let (out, mut written) = tokio::sync::mpsc::channel(Limit::QueueDepth.max());
        let issuer = access.issuer.clone();
        let audit = Records::new(issuer, Arc::clone(&clock) as Arc<dyn Clock>, out);
        let service = router(
            "one".to_owned(),
            Arc::new(MemoryStore::new()),
            access,
            audit,
        );
        let tasks = Runtime::new().unwrap();
        let kept = Arc::clone(&records);
        tasks.spawn(async move {
            while let Some(record) = written.recv().await {
                kept.lock().unwrap().push(record);
            }
        });
        let listener = tasks.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tasks.spawn(async { axum::serve(listener, service).await });
        Self {
            tasks,
            url: url.parse().unwrap(),
            clock,
            tokens,
            records,
        }
    }

    fn token(&self, name: &str) -> AccessToken {
        AccessToken::new(self.tokens[name].join("."))
    }

    fn client(&self) -> HttpStateService {
        let network = Network::new(&[], &[]).unwrap();
        HttpStateService::new(&network, self.url.clone(), self.tasks.handle().clone()).unwrap()
    }

    fn open(&self, token: AccessToken) -> Result<Box<dyn StateStore>, StoreError> {
        let (store, capabilities) = self.client().open(token)?;
        assert_eq!((&*capabilities.id, capabilities.live), ("one", true));
        Ok(store)
    }

    /// What alice gets for `request`, such as `PUT team/state/YQ`: the status and the error code.
    fn refusal(&self, request: &str, header: &str, body: String) -> String {
        let (method, path) = request.split_once(' ').unwrap();
        let request = self.request(method, path).body(body);
        let (name, value) = header.split_once(": ").unwrap();
        let request = request.header(name, value);
        self.tasks.block_on(async {
            let answer = request.send().await.unwrap();
            let status = answer.status().as_u16();
            let error = answer.bytes().await.unwrap();
            let error: PlatformError = serde_json::from_slice(&error).unwrap();
            format!("{status} {}", error.code)
        })
    }

    /// Alice's request for `path` on the desk.
    fn request(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        self.request_with(method, path, self.token("alice").expose())
    }

    /// A request for `path` on the desk with the access token `token`.
    fn request_with(&self, method: &str, path: &str, token: &str) -> reqwest::RequestBuilder {
        let path = format!("v1/{}/{path}", to_segment(desk().as_str()));
        let url = self.url.join(&path).unwrap();
        #[expect(
            clippy::disallowed_methods,
            reason = "a caller of the service, not the desk"
        )]
        let request = reqwest::Client::new().request(method.parse().unwrap(), url);
        request.bearer_auth(token)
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
    let long_key = to_segment(&"k".repeat(Limit::DocumentKeyBytes.max() + 1));
    for (request, header, refusal) in [
        ("PUT team/state/YQ", new, "403 permission_denied"),
        ("DELETE team/state/YQ", old, "403 permission_denied"),
        ("PUT user/state/YQ", "accept: *", "428 invalid_input"),
        ("DELETE user/state/YQ", new, "428 invalid_input"),
        ("PUT user/state/YQ", old, "412 conflict"),
        ("PUT user/state/IA", new, "400 invalid_input"),
        ("PUT user/state/YQ==", new, "400 invalid_input"),
        (
            &format!("PUT user/state/{long_key}"),
            new,
            "400 invalid_input",
        ),
        ("PUT user/sensitive/YQ", new, "400 invalid_input"),
        ("GET machine/state/YQ", "accept: *", "400 invalid_input"),
        ("GET user/state/YQ", "accept: *", "404 not_found"),
        ("GET user/state?after=a", "accept: *", "400 invalid_input"),
    ] {
        let got = service.refusal(request, header, document.clone());
        assert_eq!(got, refusal, "{request} {header}");
    }
    let put = |body| service.refusal("PUT user/state/YQ", new, body);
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

#[test]
fn a_user_has_few_streams_of_changes() {
    let service = Service::start();
    let open = || {
        let request = service.request("GET", "events");
        service.tasks.block_on(request.send()).unwrap()
    };
    let max = Limit::LiveStreamsPerUser.max();
    let mut streams: Vec<_> = (0..max).map(|_| open()).collect();
    assert!(streams.iter().all(|it| it.status().is_success()));
    let refused = service.refusal("GET events", "accept: *", String::new());
    assert_eq!(refused, "429 limit_exceeded");
    streams.pop();
    // The service sees a stream end once its connection does, which can take some seconds.
    let reopened = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        open().status().is_success()
    });
    assert!(reopened);
}

/// The records of what alice writes, deletes and is refused, and of a request with a forged token,
/// with markers in the document and the token.
fn recorded(service: &Service) -> Vec<AuditRecord> {
    let alice = service.open(service.token("alice")).unwrap();
    let (state, key) = (place(&desk(), SyncedKind::State), Key::parse("a").unwrap());
    let secret = StateDocument {
        value: serde_json::json!({ "note": "DOCSECRET" }),
        ..document(0)
    };
    let etag = alice
        .write(&state, &key, &secret, &Expected::Absent)
        .unwrap();
    alice.remove(&state, &key, &etag).unwrap();
    let body = serde_json::to_string(&secret).unwrap();
    let refused = service.refusal("PUT team/state/YQ", "if-none-match: *", body.clone());
    assert_eq!(refused, "403 permission_denied");
    service.refusal("PUT user/state/YQ==", "if-none-match: *", body.clone());
    let forged = service.request_with("PUT", "user/state/YQ", "TOKENSECRET.a.b");
    service.tasks.block_on(forged.body(body).send()).unwrap();
    for _ in 0..500 {
        let records = service.records.lock().unwrap().clone();
        if records.len() >= 5 {
            return records;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the records did not come");
}

#[test]
fn writes_and_deletes_are_recorded_by_place_never_by_document_or_token() {
    let service = Service::start();
    let records = recorded(&service);
    let types: Vec<AuditType> = records.iter().map(|record| record.type_).collect();
    let (refused, written) = (AuditType::StorageRefused, AuditType::StorageWritten);
    let deleted = AuditType::StorageDeleted;
    assert_eq!(types, [written, deleted, refused, refused, refused]);
    let [write, _, team, malformed, unsigned] = &records[..] else {
        unreachable!()
    };
    let user = write.user.as_ref().unwrap();
    assert_eq!(user.issuer.as_deref(), Some("https://login.acme.example"));
    assert!(user.id.is_some() && user.account.is_none());
    assert_eq!(write.desk.as_ref().unwrap().id, "trading");
    let storage = write.storage.as_ref().unwrap();
    let (user_state, key) = ((DocumentScope::User, DocumentKind::State), Some("a"));
    assert_eq!(
        (storage.scope.zip(storage.kind), storage.key.as_deref()),
        (Some(user_state), key)
    );
    assert_eq!(write.service.name, AuditServiceName::QordiaStateServer);
    assert!(write.hash.is_none() && write.seq.is_none(), "not sealed");
    assert_eq!(
        team.storage.as_ref().unwrap().scope,
        Some(DocumentScope::Team)
    );
    assert_eq!(team.code.unwrap().to_string(), "permission_denied");
    assert!(
        malformed.storage.is_none() && malformed.user.is_some(),
        "a key spelled wrong"
    );
    assert!(unsigned.user.is_none() && unsigned.desk.is_none() && unsigned.storage.is_none());
    assert_eq!(unsigned.code.unwrap().to_string(), "unauthenticated");
    let all = serde_json::to_string(&records).unwrap();
    let [_, _, signature] = &service.tokens["alice"];
    for secret in ["DOCSECRET", "TOKENSECRET", signature] {
        assert!(!all.contains(secret), "{secret} is in a record");
    }
}
