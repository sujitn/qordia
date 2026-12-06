//! A desk on fake ports: a recording window host, sequential ids, a recording event sink, a
//! recording transport, a fake clock and a canned fetcher.

use std::cell::Cell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use qordia_auth::fakes::{FakeBrowser, FakeEntropy, FakeIdp, FakePresence, MemorySecrets, reports};
use qordia_core::fakes::{FakeClock, SequentialIdGen};
use qordia_core::{AppId, InstanceId, Timestamp, lock};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_manifest::Manifest;
use qordia_modules::Registry;
use qordia_modules::fakes::listed;
use qordia_permissions::Command;
use qordia_runtime::{
    Caller, Event, EventSink, Fetch, FetchError, Fetched, ManifestSource, Ports, Runtime,
    StateService, StateSync, load_manifest,
};
use qordia_types::{ErrorCode, PlatformError};
use qordia_windows::fakes::{FakeWindowHost, Request};
use qordia_windows::{Corner, HostEvent, Size, WindowSpec, WindowState};
use qordia_workspace::fakes::MemoryStore;
use semver::Version;
use serde_json::{Value, json};
use url::Url;

pub(crate) fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub(crate) fn fixture(name: &str) -> ManifestSource {
    ManifestSource::File(fixture_path(name))
}

/// Runs a future that completes without waiting, as every fake here does.
pub(crate) fn now<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the fake future was pending"),
    }
}

/// Answers every fetch with one body, as if served from `url`.
pub(crate) struct CannedFetch(pub(crate) Result<Fetched, FetchError>);

impl Fetch for CannedFetch {
    fn fetch(
        &self,
        _url: &Url,
        _max: usize,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send {
        std::future::ready(self.0.clone())
    }
}

pub(crate) fn no_fetch() -> CannedFetch {
    CannedFetch(Err(FetchError::Failed("not used".to_owned())))
}

/// Records every event, as pages get it, with the instances that may hear of it.
#[derive(Default)]
pub(crate) struct Recorder(Mutex<Vec<(Value, Vec<InstanceId>)>>);

impl Recorder {
    /// The events since the last look.
    pub(crate) fn take(&self) -> Vec<(Value, Vec<InstanceId>)> {
        std::mem::take(&mut *lock(&self.0))
    }
}

impl EventSink for Recorder {
    fn publish(&self, event: &Event, audience: &[InstanceId]) {
        let event = serde_json::to_value(event).unwrap();
        lock(&self.0).push((event, audience.to_vec()));
    }
}

/// Where users sign in.
pub(crate) const ISSUER: &str = "https://login.acme.example";

/// Where the fake host opens every window.
pub(crate) const STATE: WindowState = WindowState {
    corner: Corner {
        x: 100,
        y: 80,
        dpi: 96,
    },
    size: Size::DEFAULT,
    focused: true,
};

/// The answer to a call, once there is one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Answered(Arc<Mutex<Option<Result<Value, PlatformError>>>>);

impl Answered {
    pub(crate) fn is_waiting(&self) -> bool {
        self.0.lock().unwrap().is_none()
    }

    pub(crate) fn ok(&self) -> Value {
        let answer = self.0.lock().unwrap().clone();
        answer.expect("an answer").expect("no error")
    }

    pub(crate) fn error(&self) -> (ErrorCode, String) {
        let answer = self.0.lock().unwrap().clone();
        let error = answer.expect("an answer").expect_err("an error");
        (error.code, error.message)
    }
}

pub(crate) struct Desk {
    pub(crate) runtime: Runtime,
    pub(crate) host: Arc<FakeWindowHost>,
    pub(crate) events: Arc<Recorder>,
    pub(crate) sent: Arc<RecordingTransport>,
    pub(crate) clock: Arc<FakeClock>,
    pub(crate) idp: Arc<FakeIdp>,
    pub(crate) browser: Arc<FakeBrowser>,
    pub(crate) secrets: Arc<MemorySecrets>,
    pub(crate) presence: Arc<FakePresence>,
    pub(crate) entropy: Arc<FakeEntropy>,
    /// Who signs in.
    pub(crate) user: Cell<&'static str>,
    /// What is on the computer, for a desk that starts later.
    pub(crate) store: Arc<MemoryStore>,
    /// Hears when a sync is due.
    pub(crate) due: Receiver<()>,
    posted: Cell<u32>,
}

impl Desk {
    /// A new run of this desk.
    pub(crate) fn again(&self) -> Self {
        let next = desk_on(self.store.clone());
        next.runtime.start();
        next
    }

    /// Does what the runtime asked of the host until it asks for no more, and returns that.
    pub(crate) fn serve(&self) -> Vec<Request> {
        let mut served = Vec::new();
        while let requests @ [_, ..] = &self.host.take()[..] {
            for event in requests.iter().filter_map(Request::report) {
                self.runtime.on_host_event(&event).unwrap();
            }
            served.extend_from_slice(requests);
        }
        served
    }

    /// Lets `time` pass.
    pub(crate) fn wait(&self, time: Duration) {
        self.clock.advance(time);
        self.runtime.tick();
    }

    /// Leaves the desk idle until it locks.
    pub(crate) fn idle(&self) {
        self.presence.set(Duration::from_mins(15));
        self.wait(Duration::from_mins(15));
    }

    /// Comes back to the locked desk and signs in again.
    pub(crate) fn come_back(&self) {
        self.presence.set(Duration::ZERO);
        self.runtime.tick();
        sign_in(self);
    }

    /// Reports the window of `instance` open, as the host would.
    pub(crate) fn opened(&self, instance: &InstanceId) {
        let instance = instance.clone();
        let opened = HostEvent::Opened {
            instance,
            state: STATE,
        };
        self.runtime.on_host_event(&opened).unwrap();
    }

    /// The types of the events since the last look, such as `app.launched`.
    pub(crate) fn event_types(&self) -> Vec<Value> {
        let events = self.events.take().into_iter();
        events.map(|(mut event, _)| event["type"].take()).collect()
    }

    /// An instance of `app` whose window is open.
    pub(crate) fn open(&self, app_id: &str) -> InstanceId {
        let instance = self.runtime.launch_app(&app(app_id)).unwrap();
        self.opened(&instance);
        instance
    }

    /// Calls `command` from the page of `from`.
    pub(crate) fn call(&self, from: &InstanceId, command: Command, args: &Value) -> Answered {
        self.call_as(&Caller::App(from.clone()), command, args)
    }

    pub(crate) fn call_as(&self, caller: &Caller, command: Command, args: &Value) -> Answered {
        let answered = Answered::default();
        let slot = answered.clone();
        let reply = Box::new(move |answer: Result<_, _>| {
            let answer = answer.map(|answer| serde_json::to_value(answer).unwrap());
            *slot.0.lock().unwrap() = Some(answer);
        });
        self.runtime.call(caller, command, args, reply);
        answered
    }

    /// Reports the window of `instance` open, and its page joins the agent.
    pub(crate) fn join(&self, instance: &InstanceId) {
        self.opened(instance);
        self.runtime.fdc3_connect(instance, || {}).unwrap();
    }

    /// An instance of `app` whose window is open and whose page has joined the agent.
    pub(crate) fn joined(&self, app_id: &str) -> InstanceId {
        let instance = self.runtime.launch_app(&app(app_id)).unwrap();
        self.join(&instance);
        instance
    }

    /// Posts an FDC3 request from `from`, under a request id of its own.
    pub(crate) fn post(&self, from: &InstanceId, kind: &str, payload: &Value) {
        self.posted.set(self.posted.get() + 1);
        let request = format!("r{}", self.posted.get());
        let meta = json!({ "requestUuid": request, "timestamp": "2026-12-02T11:30:00.000Z" });
        let message = json!({ "type": kind, "meta": meta, "payload": payload });
        self.runtime.fdc3_post(from, &message.to_string()).unwrap();
    }

    /// The one message sent since the last look, with its instance.
    pub(crate) fn one_sent(&self) -> (String, Value) {
        let mut sent = self.sent.take();
        assert_eq!(sent.len(), 1, "{sent:?}");
        sent.remove(0)
    }
}

pub(crate) fn desk() -> Desk {
    desk_on(Arc::default())
}

/// The desk, with what `store` has.
fn desk_on(store: Arc<MemoryStore>) -> Desk {
    let manifest = now(load_manifest(&fixture("qordia.json"), &no_fetch()));
    desk_for(manifest.unwrap(), store)
}

/// The same desk, where users sign in and the chart may use the scope `trades`.
pub(crate) fn desk_with_sign_in() -> Desk {
    desk_for(manifest_with_sign_in(), Arc::default())
}

/// The manifest of [`desk_with_sign_in`], which names a state service too.
pub(crate) fn manifest_with_sign_in() -> Manifest {
    let text = std::fs::read(fixture_path("qordia.json")).unwrap();
    let mut manifest: Value = serde_json::from_slice(&text).unwrap();
    manifest["auth"] = json!({
        "issuer": ISSUER, "clientId": "desk", "scopes": ["trades", "documents"],
        "session": { "idleMinutes": 15 },
    });
    manifest["apps"][1]["auth"] = json!({ "scopes": ["openid", "trades"] });
    manifest["state"]["remote"] = json!({
        "url": "https://state.acme.example", "scopes": ["documents"],
    });
    let location = Url::from_file_path(fixture_path("qordia.json")).unwrap();
    qordia_manifest::parse(manifest.to_string().as_bytes(), &location).unwrap()
}

pub(crate) fn desk_for(manifest: Manifest, store: Arc<MemoryStore>) -> Desk {
    desk_with(manifest, Registry::default(), store, None)
}

/// The desk of `manifest`, with a module for each manifest in `modules`, none of them left out.
pub(crate) fn desk_with_modules(manifest: Manifest, modules: &[Value]) -> Desk {
    let listed = modules.iter().map(|module| {
        let id = module["id"].as_str().unwrap();
        let at = format!("file:///desk/modules/{id}/qordia-module.json");
        let at = Url::parse(&at).unwrap();
        listed(qordia_modules::parse(module.to_string().as_bytes(), &at).unwrap())
    });
    let apps: Vec<AppId> = manifest.apps().iter().map(|app| app.id.clone()).collect();
    let (registry, problems) = Registry::build(listed.collect(), &apps, &Version::new(0, 1, 0));
    assert_eq!(registry.modules().len(), modules.len(), "{problems:?}");
    desk_with(manifest, registry, Arc::default(), None)
}

pub(crate) fn desk_with(
    manifest: Manifest,
    modules: Registry,
    store: Arc<MemoryStore>,
    service: Option<Arc<dyn StateService>>,
) -> Desk {
    let (host, events) = (
        Arc::new(FakeWindowHost::new()),
        Arc::new(Recorder::default()),
    );
    let sent = Arc::new(RecordingTransport::new());
    let clock = Arc::new(FakeClock::new(Timestamp::from_millis(1_796_211_045_123)));
    let (idp, browser) = (
        Arc::new(FakeIdp::default()),
        Arc::new(FakeBrowser::default()),
    );
    let secrets = Arc::new(MemorySecrets::default());
    let (due, dues) = sync_channel(1);
    let (presence, entropy) = (
        Arc::new(FakePresence::default()),
        Arc::new(FakeEntropy::default()),
    );
    let ports = Ports {
        host: host.clone(),
        ids: Arc::new(SequentialIdGen::new()),
        events: events.clone(),
        transport: sent.clone(),
        clock: clock.clone(),
        idp: idp.clone(),
        browser: browser.clone(),
        secrets: secrets.clone(),
        presence: presence.clone(),
        entropy: entropy.clone(),
        state: store.clone(),
        sync: service.map(|service| StateSync { service, due }),
    };
    Desk {
        runtime: Runtime::new(manifest, modules, ports),
        host,
        events,
        sent,
        clock,
        idp,
        browser,
        secrets,
        presence,
        entropy,
        user: Cell::new("alice"),
        store,
        due: dues,
        posted: Cell::new(0),
    }
}

/// The launcher's page calls `command`.
pub(crate) fn launcher(desk: &Desk, command: Command) -> Answered {
    desk.call_as(&Caller::Launcher, command, &json!({}))
}

/// The provider and the browser do once what they were asked.
pub(crate) fn respond(desk: &Desk) {
    let auth = desk.runtime.manifest().auth().unwrap();
    let now = desk.clock.advance(Duration::ZERO);
    for report in reports(auth, desk.user.get(), &desk.idp, &desk.browser, now) {
        desk.runtime.on_auth_report(report);
    }
}

/// Signs the user in, and returns the answer the launcher got.
pub(crate) fn sign_in(desk: &Desk) -> Answered {
    let answer = launcher(desk, Command::SignIn);
    // The sign-in page's address, the page itself, and the code.
    for _ in 0..3 {
        respond(desk);
    }
    answer
}

/// A desk where alice has signed in, with her start workspace open.
pub(crate) fn signed_in() -> Desk {
    let desk = desk_with_sign_in();
    signed_in_on(&desk);
    desk
}

/// Starts `desk` and signs alice in, then opens every window it asks for. Returns those.
pub(crate) fn signed_in_on(desk: &Desk) -> Vec<WindowSpec> {
    desk.runtime.start();
    sign_in(desk);
    let mut opened = Vec::new();
    for request in desk.host.take() {
        if let Request::Open(spec) = request {
            desk.opened(&spec.instance);
            opened.push(spec);
        }
    }
    desk.events.take();
    opened
}

pub(crate) fn app(id: &str) -> AppId {
    AppId::parse(id).unwrap()
}
