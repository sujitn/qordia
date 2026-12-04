//! The Qordia runtime compiled to WebAssembly for `@qordia/testing`: the one the shell runs, with
//! its windows in memory, so app tests exercise the one implementation. Only strings and numbers
//! cross the boundary, so the same code runs in native tests.
#![forbid(unsafe_code)]

mod sign_in;

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use qordia_auth::fakes::{FakeEntropy, FakePresence, MemorySecrets};
use qordia_core::fakes::{FakeClock, SequentialIdGen};
use qordia_core::{AppId, Clock, InstanceId, Timestamp, lock};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_permissions::Command;
use qordia_runtime::{Answer, Caller, Event, EventSink, Ports, Runtime};
use qordia_types::PlatformError;
use qordia_windows::fakes::{FakeWindowHost, Request};
use qordia_windows::{HostEvent, Position, WindowSpec, WindowState};
use qordia_workspace::fakes::MemoryStore;
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;
use wasm_bindgen::prelude::wasm_bindgen;

use sign_in::Provider;

/// Where a test desk's manifest claims to come from. Relative URLs, such as image paths,
/// resolve against it as they would for a desk served over https.
const LOCATION: &str = "https://desk.example/qordia.json";

/// A test desk: the runtime for the apps of one platform manifest.
#[wasm_bindgen]
pub struct Desk {
    runtime: Runtime,
    host: Arc<FakeWindowHost>,
    sent: Arc<RecordingTransport>,
    events: Arc<Events>,
    clock: Arc<FakeClock>,
    provider: Provider,
    /// The window with the keyboard.
    focused: Cell<Option<InstanceId>>,
}

/// What the runtime did with one call, as JSON for the test kit.
#[derive(Serialize)]
struct Done {
    /// Each desktop agent message, with the instance it goes to, in order.
    messages: Vec<Delivery>,
    /// What happened to windows, with the instances that may hear of it, in order.
    events: Vec<Happened>,
    /// The app instances to start.
    launches: Vec<Started>,
    /// The answer to a call, as `{ "Ok" }` or `{ "Err" }`.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<Result<Answer, PlatformError>>,
}

#[derive(Serialize)]
struct Delivery {
    to: String,
    message: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    instance_id: String,
    app_id: String,
}

#[derive(Serialize)]
struct Happened {
    to: Vec<String>,
    event: Event,
}

/// Keeps the events of one call.
#[derive(Default)]
struct Events(Mutex<Vec<Happened>>);

impl EventSink for Events {
    fn publish(&self, event: &Event, audience: &[InstanceId]) {
        lock(&self.0).push(Happened {
            to: audience.iter().map(ToString::to_string).collect(),
            event: event.clone(),
        });
    }
}

#[wasm_bindgen]
impl Desk {
    /// A desk for `manifest`, a platform manifest (`qordia.json`) as JSON, at `now`. If users sign
    /// in to it, one has.
    ///
    /// # Errors
    ///
    /// The manifest's problems, each with its fix.
    #[wasm_bindgen(constructor)]
    pub fn new(manifest: &str, now: u64) -> Result<Desk, String> {
        let location = Url::parse(LOCATION).map_err(|e| e.to_string())?;
        let manifest =
            qordia_manifest::parse(manifest.as_bytes(), &location).map_err(|e| e.to_string())?;
        let host = Arc::new(FakeWindowHost::new());
        let sent = Arc::new(RecordingTransport::new());
        let events = Arc::new(Events::default());
        let clock = Arc::new(FakeClock::new(Timestamp::from_millis(now)));
        let provider = Provider::default();
        let ports = Ports {
            host: host.clone(),
            ids: Arc::new(SequentialIdGen::new()),
            events: events.clone(),
            transport: sent.clone(),
            clock: clock.clone(),
            idp: provider.idp.clone(),
            browser: provider.browser.clone(),
            secrets: Arc::new(MemorySecrets::default()),
            presence: Arc::new(FakePresence::default()),
            entropy: Arc::new(FakeEntropy::default()),
            state: Arc::new(MemoryStore::new()),
        };
        let desk = Self {
            runtime: Runtime::new(manifest, ports),
            host,
            sent,
            events,
            clock,
            provider,
            focused: Cell::new(None),
        };
        let (user, sign_in) = (Caller::Launcher, Command::SignIn);
        desk.runtime
            .call(&user, sign_in, &json!({}), Box::new(drop));
        // That opens the start workspace. A test opens the windows it wants.
        for window in desk.settle()? {
            let instance = InstanceId::parse(&window.instance_id).map_err(|e| e.to_string())?;
            let closed = desk.runtime.on_host_event(&HostEvent::Closed(instance));
            closed.map_err(|e| e.to_string())?;
        }
        desk.done(None)?;
        Ok(desk)
    }

    /// Opens a window of the app `app_id`, as the desk's user would, and returns its instance
    /// id. The next input reports what else that did.
    ///
    /// # Errors
    ///
    /// When the manifest has no such app, or the desk has as many windows as it can hold.
    pub fn open(&self, app_id: &str) -> Result<String, String> {
        let app = AppId::parse(app_id).map_err(|e| e.to_string())?;
        let instance = self.runtime.launch_app(&app).map_err(|e| e.to_string())?;
        self.settle()?;
        Ok(instance.to_string())
    }

    /// The page in the window of `instance_id` joins the desktop agent, at `now` (milliseconds
    /// since the Unix epoch). Returns what the runtime did, as JSON.
    ///
    /// # Errors
    ///
    /// When no such window is open.
    pub fn connect(&self, instance_id: &str, now: u64) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        let instance = InstanceId::parse(instance_id).map_err(|e| e.to_string())?;
        let joined = self.runtime.fdc3_connect(&instance, || {});
        joined.map_err(|e| e.to_string())?;
        self.done(None)
    }

    /// Runs `command` with `args`, as JSON, for the page in the window of `instance_id`, at
    /// `now`. Returns what the runtime did, as JSON, with the answer.
    ///
    /// # Errors
    ///
    /// When the instance id or the JSON is malformed, or there is no such command.
    pub fn call(
        &self,
        instance_id: &str,
        command: &str,
        args: &str,
        now: u64,
    ) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        let caller = Caller::App(InstanceId::parse(instance_id).map_err(|e| e.to_string())?);
        let known = Command::named(command);
        let command = known.ok_or_else(|| format!("no command is named `{command}`"))?;
        let args: Value = serde_json::from_str(args).map_err(|e| e.to_string())?;
        let answer = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&answer);
        let reply = move |given| {
            *lock(&slot) = Some(given);
        };
        self.runtime.call(&caller, command, &args, Box::new(reply));
        self.done(Some(&answer))
    }
}

/// Where a call's answer arrives.
type Slot = Mutex<Option<Result<Answer, PlatformError>>>;

impl Desk {
    /// What the runtime did, as JSON, with any answer.
    fn done(&self, answer: Option<&Slot>) -> Result<String, String> {
        let launches = self.settle()?;
        let messages = self.sent.take().into_iter();
        let done = Done {
            messages: messages
                .map(|(to, message)| Delivery { to, message })
                .collect(),
            events: std::mem::take(&mut *lock(&self.events.0)),
            launches,
            answer: answer.and_then(|slot| lock(slot).take()),
        };
        serde_json::to_string(&done).map_err(|e| e.to_string())
    }

    /// Does at once what the runtime asked of the sign-in provider and its window host, and
    /// returns the windows it opened. Every window is open once this returns, so no call waits for
    /// one, and one pass is enough.
    fn settle(&self) -> Result<Vec<Started>, String> {
        self.provider.answer(&self.runtime, self.clock.now());
        let mut launches = Vec::new();
        for request in self.host.take() {
            if let Request::Open(spec) = &request {
                launches.push(Started {
                    instance_id: spec.instance.to_string(),
                    app_id: spec.app.to_string(),
                });
            }
            for report in self.reports(request) {
                let taken = self.runtime.on_host_event(&report);
                taken.map_err(|e| e.to_string())?;
            }
        }
        Ok(launches)
    }

    /// What a desktop would report after `request`. New windows open at its top left corner
    /// unless told otherwise, with the keyboard.
    fn reports(&self, request: Request) -> Vec<HostEvent> {
        let focus = |instance: &InstanceId, focused| HostEvent::Focused {
            instance: instance.clone(),
            focused,
        };
        let blur = |next: &InstanceId| {
            let last = self.focused.replace(Some(next.clone()));
            let last = last.filter(|last| last != next);
            last.map(|last| focus(&last, false))
        };
        match request {
            Request::Open(WindowSpec {
                instance,
                position,
                size,
                ..
            }) => {
                let state = WindowState {
                    position: position.unwrap_or(Position { x: 0, y: 0 }),
                    size,
                    focused: true,
                };
                let blurred = blur(&instance);
                let opened = HostEvent::Opened { instance, state };
                blurred.into_iter().chain([opened]).collect()
            }
            Request::Focus(instance) => {
                let blurred = blur(&instance);
                let focused = focus(&instance, true);
                blurred.into_iter().chain([focused]).collect()
            }
            Request::Move(instance, position) => vec![HostEvent::Moved { instance, position }],
            Request::Resize(instance, size) => vec![HostEvent::Resized { instance, size }],
            Request::Close(instance) => vec![HostEvent::Closed(instance)],
            Request::ShowApps(_) | Request::ShowLauncher(_) => Vec::new(),
        }
    }
}
