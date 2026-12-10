//! The Qordia runtime compiled to WebAssembly for `@qordia/testing`: the one the shell runs, with
//! its windows in memory, so app tests exercise the one implementation. Only strings and numbers
//! cross the boundary, so the same code runs in native tests.
#![forbid(unsafe_code)]

mod monitors;
mod sign_in;

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use qordia_audit::Auditor;
use qordia_auth::fakes::{FakeEntropy, FakePresence, MemorySecrets};
use qordia_core::fakes::{FakeClock, SequentialIdGen};
use qordia_core::{AppId, Clock, InstanceId, Limit, Timestamp, lock};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_manifest::{Hotkey, Manifest};
use qordia_modules::Registry;
use qordia_modules::fakes::listed;
use qordia_permissions::Command;
use qordia_runtime::fakes::{RecordingEvents, RecordingNotifier};
use qordia_runtime::{Answer, Caller, Hotkeys, Ports, Runtime};
use qordia_types::PlatformError;
use qordia_windows::fakes::{FakeWindowHost, Request};
use qordia_windows::{HostEvent, Kind, WindowSpec};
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
    events: Arc<RecordingEvents>,
    notifier: Arc<RecordingNotifier>,
    clock: Arc<FakeClock>,
    provider: Provider,
    answers: Arc<Mutex<Vec<Answered>>>,
    /// The window with the keyboard.
    focused: Cell<Option<InstanceId>>,
}

/// The number of a call, and its answer as `{ "Ok" }` or `{ "Err" }`.
type Answered = (u32, Result<Answer, PlatformError>);

/// A test desk has no hotkeys: a test runs a command itself.
struct NoHotkeys;

impl Hotkeys for NoHotkeys {
    fn set(&self, _: &[Hotkey]) {}
}

/// What the runtime did with one input, as JSON for the test kit.
#[derive(Default, Serialize)]
struct Done {
    /// Each desktop agent message, with the instance it goes to, in order.
    messages: Vec<Delivery>,
    /// What happened to windows, with the instances that may hear of it, in order.
    events: Vec<Happened>,
    /// The app and module instances to start.
    launches: Vec<Started>,
    answers: Vec<Answered>,
    /// The title and body of each notification the operating system showed, in order.
    notifications: Vec<(String, String)>,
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
    /// Whether it is a module's window.
    module: bool,
}

#[derive(Serialize)]
struct Happened {
    to: Vec<String>,
    event: Value,
}

impl From<(Value, Vec<InstanceId>)> for Happened {
    fn from((event, audience): (Value, Vec<InstanceId>)) -> Self {
        let to = audience.iter().map(ToString::to_string).collect();
        Self { to, event }
    }
}

#[wasm_bindgen]
impl Desk {
    /// A desk for `manifest`, a platform manifest (`qordia.json`) as JSON, with the modules of
    /// `modules`, a JSON array of module manifests (`qordia-module.json`), at `now`, and with
    /// `dev` as `--dev` starts one. [`start`] starts it.
    ///
    /// [`start`]: Desk::start
    ///
    /// # Errors
    ///
    /// The manifests' problems, each with its fix, or the problems of the modules when the desk
    /// would leave one out.
    #[wasm_bindgen(constructor)]
    pub fn new(manifest: &str, modules: &str, now: u64, dev: bool) -> Result<Desk, String> {
        let location = Url::parse(LOCATION).map_err(|e| e.to_string())?;
        let manifest =
            qordia_manifest::parse(manifest.as_bytes(), &location).map_err(|e| e.to_string())?;
        let modules = registry(&manifest, modules, &location)?;
        let host = Arc::new(FakeWindowHost::new());
        let sent = Arc::new(RecordingTransport::new());
        let events = Arc::new(RecordingEvents::default());
        let notifier = Arc::new(RecordingNotifier::default());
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
            sync: None,
            notifier: notifier.clone(),
            hotkeys: Arc::new(NoHotkeys),
            // Nothing keeps the records of a desk in a test.
            audit: Arc::new(Auditor::new(
                qordia_audit::fakes::origin(),
                clock.clone(),
                Vec::new(),
            )),
            telemetry: None,
        };
        let desk = Self {
            runtime: Runtime::new(manifest, modules, ports).with_dev(dev),
            host,
            sent,
            events,
            notifier,
            clock,
            provider,
            answers: Arc::default(),
            focused: Cell::new(None),
        };
        Ok(desk)
    }

    /// Starts the desk and signs its user in, if it has sign-in, which opens the start workspace
    /// and the modules' windows. It closes the workspace's, as a test opens the windows it wants,
    /// and returns the modules' as launches. Call it once, before any other input.
    ///
    /// # Errors
    ///
    /// When a window could not open or close.
    pub fn start(&self) -> Result<String, String> {
        self.runtime.start();
        let (user, sign_in) = (Caller::SignIn, Command::SignIn);
        self.runtime
            .call(&user, sign_in, &json!({}), Box::new(drop));
        let (modules, apps): (Vec<_>, Vec<_>) =
            self.settle()?.into_iter().partition(|window| window.module);
        for window in apps {
            let instance = InstanceId::parse(&window.instance_id).map_err(|e| e.to_string())?;
            let closed = self.runtime.on_host_event(&HostEvent::Closed(instance));
            closed.map_err(|e| e.to_string())?;
        }
        // No page has joined yet to hear what starting did.
        self.done()?;
        let started = Done {
            launches: modules,
            ..Done::default()
        };
        serde_json::to_string(&started).map_err(|e| e.to_string())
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
        self.done()
    }

    /// Runs `command` with `args`, as JSON, for the page in the window of `instance_id`, at
    /// `now`. Returns what the runtime did, as JSON. Its answer to this call has the `number` of
    /// it, and may come with a later input.
    ///
    /// # Errors
    ///
    /// When the instance id or the JSON is malformed, or there is no such command.
    pub fn call(
        &self,
        number: u32,
        instance_id: &str,
        command: &str,
        args: &str,
        now: u64,
    ) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        let instance = InstanceId::parse(instance_id).map_err(|e| e.to_string())?;
        let caller = match self.runtime.window_key(&instance) {
            Ok((Kind::Module, _)) => Caller::Module(instance),
            _ => Caller::App(instance),
        };
        let known = Command::named(command);
        let command = known.ok_or_else(|| format!("no command is named `{command}`"))?;
        let args: Value = serde_json::from_str(args).map_err(|e| e.to_string())?;
        let answers = Arc::clone(&self.answers);
        let reply = move |answer| lock(&answers).push((number, answer));
        self.runtime.call(&caller, command, &args, Box::new(reply));
        self.done()
    }

    /// Lets time pass until `now`. Returns what the runtime did, as JSON.
    ///
    /// # Errors
    ///
    /// When the runtime refuses what its window host reports.
    pub fn tick(&self, now: u64) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        self.runtime.tick();
        self.done()
    }

    /// Changes the monitors to `monitors`, a JSON list of monitors in physical pixels with the
    /// primary one first, at `now`, and lets the desk tick until the change settles, so modules
    /// hear of it. Returns what the runtime did, as JSON.
    ///
    /// # Errors
    ///
    /// When `monitors` are not monitors, or the runtime refuses what its window host reports.
    pub fn plug(&self, monitors: &str, now: u64) -> Result<String, String> {
        let monitors = monitors::monitors(monitors)?;
        self.clock.set(Timestamp::from_millis(now));
        // A test desk ticks only as tests wait, so it may not have seen the monitors as they
        // were. Before and after the change: one tick to see the monitors, one to settle them.
        self.runtime.tick();
        self.runtime.tick();
        self.host.plug(monitors);
        self.runtime.tick();
        self.runtime.tick();
        self.done()
    }
}

impl Desk {
    /// What the runtime did, as JSON.
    fn done(&self) -> Result<String, String> {
        let launches = self.settle()?;
        let messages = self.sent.take().into_iter();
        let done = Done {
            messages: messages
                .map(|(to, message)| Delivery { to, message })
                .collect(),
            events: self.events.take().into_iter().map(Happened::from).collect(),
            launches,
            answers: std::mem::take(&mut *lock(&self.answers)),
            notifications: self.notifier.take(),
        };
        serde_json::to_string(&done).map_err(|e| e.to_string())
    }

    /// Does at once what the runtime asked of the sign-in provider and its window host, and
    /// returns the windows it opened. Every window is open once this returns, so no call waits for
    /// one.
    fn settle(&self) -> Result<Vec<Started>, String> {
        self.provider.answer(&self.runtime, self.clock.now());
        let mut launches = Vec::new();
        // Windows that close may make room for others, which open in the second pass.
        for request in (0..2).flat_map(|_| self.host.take()) {
            if let Request::Open(spec) = &request {
                launches.push(Started {
                    instance_id: spec.instance.to_string(),
                    app_id: spec.app.to_string(),
                    module: spec.kind == Kind::Module,
                });
            }
            for report in self.reports(&request) {
                let taken = self.runtime.on_host_event(&report);
                taken.map_err(|e| e.to_string())?;
            }
        }
        Ok(launches)
    }

    /// What a desktop would report after `request`. A window that opens has the keyboard.
    fn reports(&self, request: &Request) -> impl Iterator<Item = HostEvent> {
        let focused = match request {
            Request::Open(WindowSpec { instance, .. }) | Request::Focus(instance) => {
                let last = self.focused.replace(Some(instance.clone()));
                last.filter(|last| last != instance)
            }
            _ => None,
        };
        let blurred = focused.map(|instance| HostEvent::Focused {
            instance,
            focused: false,
        });
        blurred.into_iter().chain(request.report())
    }
}

/// The registry of `modules`, a JSON array of module manifests, for the desk of `manifest` at
/// `location`. Each is listed as if from npm, with no ceiling, and checked against this runtime's
/// version. As in the runtime, a module keeps running when one of its contributions is dropped.
fn registry(manifest: &Manifest, modules: &str, location: &Url) -> Result<Registry, String> {
    let modules: Vec<Value> = serde_json::from_str(modules).map_err(|e| e.to_string())?;
    Limit::Modules
        .check(modules.len())
        .map_err(|e| e.to_string())?;
    let mut list = Vec::new();
    for (n, module) in modules.iter().enumerate() {
        let at = location.join(&format!("modules/{n}/qordia-module.json"));
        let at = at.map_err(|e| e.to_string())?;
        let parsed = qordia_modules::parse(module.to_string().as_bytes(), &at);
        list.push(listed(parsed.map_err(|e| e.to_string())?));
    }
    let apps: Vec<AppId> = manifest.apps().iter().map(|app| app.id.clone()).collect();
    let version = semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    let (registry, problems) = Registry::build(list, &apps, &version);
    let left_out: Vec<String> = problems
        .iter()
        .filter(|problem| problem.left_out.is_some())
        .map(ToString::to_string)
        .collect();
    if left_out.is_empty() {
        Ok(registry)
    } else {
        Err(left_out.join("\n"))
    }
}
