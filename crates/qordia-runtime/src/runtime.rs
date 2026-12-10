//! One running desk and its use cases: what pages call, app and module windows, and the
//! desktop agent.

mod answers;
mod calls;
mod choices;
mod choosing;
mod commanding;
mod edges;
mod fdc3;
mod gauges;
mod hotkeys;
mod inspecting;
mod intercepting;
mod layouts;
mod modules;
mod monitors;
mod notifying;
mod refusals;
mod saving;
mod session;
mod settings;
mod state;
mod sync;
mod traces;
mod windows;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use core::time::Duration;
use qordia_audit::{Auditor, Telemetry};
use qordia_auth::{Broker, Browser, Entropy, IdpClient, Presence, SecretStore};
use qordia_core::{AppId, AppKey, Clock, IdGen, InstanceId, lock};
use qordia_fdc3::{Agent, Directory, Transport};
use qordia_manifest::{App, Manifest};
use qordia_modules::Registry;
use qordia_permissions::{Access, Principal};
use qordia_windows::{Kind, WindowError, WindowHost, WindowRegistry};
use qordia_workspace::{Documents, StateStore};

pub use answers::{Answer, Reply};
pub use calls::Caller;
pub use choosing::Chosen;

use crate::activity::Activity;
use crate::error::RuntimeError;
use crate::events::{EventSink, Hotkeys, SystemNotifier};
use crate::reloading::Reloading;
use crate::state::StateSync;
use choosing::Choosing;
use edges::Edges;
use intercepting::Intercepting;
use layouts::Layout;
use modules::ModuleWindows;
use monitors::Monitors;
use notifying::Notifying;
use session::Session;
use windows::{Owned, Start, Waiting};

/// How often the host lets time pass, with [`Runtime::tick`]. A wait times out at most this
/// long after its deadline.
pub const TICK: Duration = Duration::from_millis(500);

/// How long a choice or a notification waits for the page of its module to listen, as the desk
/// starts or someone signs in.
const LISTEN_WAIT: Duration = Duration::from_secs(10);

/// How long a run that ends waits for its audit records to be written and sent.
pub const AUDIT_WAIT: Duration = Duration::from_secs(2);

/// The adapters the runtime drives. Shared, so the composition root can keep a handle.
pub struct Ports {
    /// Opens and closes windows.
    pub host: Arc<dyn WindowHost>,
    /// Source of instance ids.
    pub ids: Arc<dyn IdGen>,
    /// Where events go.
    pub events: Arc<dyn EventSink>,
    /// The operating system's notifications.
    pub notifier: Arc<dyn SystemNotifier>,
    /// The keys the operating system gives the desk.
    pub hotkeys: Arc<dyn Hotkeys>,
    /// Carries the desktop agent's messages to app instances.
    pub transport: Arc<dyn Transport>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// Talks to the sign-in provider.
    pub idp: Arc<dyn IdpClient>,
    /// Where the user signs in.
    pub browser: Arc<dyn Browser>,
    /// Keeps the session between runs.
    pub secrets: Arc<dyn SecretStore>,
    /// Whether the user is there.
    pub presence: Arc<dyn Presence>,
    /// Randomness for sign-ins.
    pub entropy: Arc<dyn Entropy>,
    /// Keeps layouts and state on this computer.
    pub state: Arc<dyn StateStore>,
    /// Keeps them for the user's other computers, if the manifest names a state service.
    pub sync: Option<StateSync>,
    /// Records what IT may have to account for.
    pub audit: Arc<Auditor>,
    /// Where spans go, if policy wants traces.
    pub telemetry: Option<Arc<dyn Telemetry>>,
}

/// One running desk: its manifest and modules, its windows, its FDC3 desktop agent and the ports
/// it works through.
pub struct Runtime {
    manifest: Manifest,
    modules: Registry,
    registry: Mutex<WindowRegistry>,
    module_windows: Mutex<ModuleWindows>,
    /// The strip each module window keeps while it shows. Held across the calls to the host that
    /// keep or give back a strip (see `runtime/edges.rs`), never across any other port call, and
    /// never taken while `module_windows` is held.
    edges: Mutex<Edges>,
    agent: Mutex<Agent>,
    /// The intent choices waiting for the user. Held only to read or write them.
    choosing: Mutex<Choosing>,
    /// The notifications waiting for the notification center. Held only to read or write them.
    notifying: Mutex<Notifying>,
    /// The page that handles each module's command. Held only to read or write it.
    handling: Mutex<commanding::Handling>,
    /// The interceptors that listen, and the broadcasts held for them. Taken last.
    intercepting: Mutex<Intercepting>,
    waiting: Mutex<Vec<Waiting>>,
    /// Drives the user's session, if the manifest has `auth`.
    broker: Option<Mutex<Broker<Reply>>>,
    /// Held only to read or write it.
    session: Mutex<Session>,
    /// What belongs to each app window. Held only to read or write it.
    owned: Mutex<BTreeMap<InstanceId, Owned>>,
    /// The desk's layout. The registry may be taken while it is held, but no port is called.
    layout: Mutex<Layout>,
    /// Held only to read or write it.
    monitors: Mutex<Monitors>,
    /// Held while apps hear what a state key has become.
    telling: Mutex<()>,
    /// Which desk window has the keyboard. Held while the hotkeys port is told, so the system
    /// hears of each change in order; taken before the session and the window registries, never
    /// after.
    keyboard: Mutex<Option<InstanceId>>,
    /// Whether the secret store still has a session that is over. Changes with the broker held.
    uncleared: AtomicBool,
    /// What happened lately, on a desk started with `--dev` only.
    activity: Option<Activity>,
    /// The modules on this computer, whose windows load them again when they change, on a desk
    /// started with `--dev` only.
    reloading: Option<Reloading>,
    /// Why each module the desk lists but did not load was left out.
    left_out: Mutex<Vec<String>>,
    /// Layouts and state.
    documents: Documents,
    ports: Ports,
}

impl Runtime {
    /// A runtime for `manifest` and its `modules`, with no windows open. Only the desk that runs
    /// makes one, so its run of audit records begins.
    #[must_use]
    pub fn new(manifest: Manifest, modules: Registry, ports: Ports) -> Self {
        ports.audit.begin();
        let listed = modules.modules().iter().map(|loaded| &loaded.module);
        let agent = Agent::new(Directory::new(&manifest, listed));
        let broker = manifest
            .auth()
            .map(|auth| Broker::new(manifest.desk_id(), auth));
        let documents = Documents {
            store: Arc::clone(&ports.state),
            by: InstanceId::generate(&*ports.ids).to_string().into(),
            edited: ports.sync.as_ref().map(|sync| sync.due.clone()),
        };
        Self {
            manifest,
            modules,
            registry: Mutex::new(WindowRegistry::new()),
            module_windows: Mutex::default(),
            edges: Mutex::default(),
            agent: Mutex::new(agent),
            choosing: Mutex::default(),
            notifying: Mutex::default(),
            handling: Mutex::default(),
            intercepting: Mutex::default(),
            waiting: Mutex::new(Vec::new()),
            session: Mutex::new(Session::new(broker.as_ref())),
            broker: broker.map(Mutex::new),
            owned: Mutex::new(BTreeMap::new()),
            layout: Mutex::new(Layout::default()),
            monitors: Mutex::new(Monitors::default()),
            telling: Mutex::new(()),
            keyboard: Mutex::default(),
            uncleared: AtomicBool::new(false),
            activity: None,
            reloading: None,
            left_out: Mutex::default(),
            documents,
            ports,
        }
    }

    /// The desk's manifest.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// What each app may do over IPC, for the host to enforce before any window opens.
    #[must_use]
    pub fn access(&self) -> Vec<Access> {
        let apps = self.manifest.apps().iter();
        apps.map(|app| qordia_permissions::decide(app.into()))
            .collect()
    }

    /// What each module may do over IPC, likewise.
    #[must_use]
    pub fn module_access(&self) -> Vec<Access> {
        let modules = self.modules.modules().iter();
        let modules = modules.map(|loaded| qordia_permissions::decide(Principal::Module(loaded)));
        modules.collect()
    }

    /// Opens a window of `app`. The window counts as launched once the host reports it opened.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::UnknownApp`] for an app not in the manifest, [`RuntimeError::Auth`] when
    /// nobody is signed in, [`RuntimeError::Window`] at a window cap, and [`RuntimeError::Host`]
    /// when the host refuses the request.
    pub fn launch_app(&self, app: &AppId) -> Result<InstanceId, RuntimeError> {
        self.launch(app, Start::default())
    }

    /// Lets time pass, which fails what has waited too long. The host calls it every [`TICK`].
    pub fn tick(&self) {
        self.layout_tick();
        self.check_monitors();
        self.session_tick();
        self.interceptors_tick();
        self.fdc3_tick();
        self.choices_tick();
        self.notifications_tick();
        self.expire_waiting();
        self.reload_modules();
        self.ports.audit.tick();
    }

    /// The run is ending: the audit records and spans it holds are written and sent, for at most
    /// [`AUDIT_WAIT`] in all.
    pub fn exiting(&self) {
        let (telemetry, clock) = (self.ports.telemetry.as_deref(), &self.ports.clock);
        if let Some(telemetry) = telemetry {
            telemetry.end();
        }
        let started = clock.now();
        self.ports.audit.flush(AUDIT_WAIT);
        if let Some(telemetry) = telemetry {
            let waited = clock.now().saturating_since(started);
            telemetry.flush(AUDIT_WAIT.saturating_sub(waited));
        }
    }

    /// The manifest's app `id`.
    fn app(&self, id: &AppId) -> Result<&App, RuntimeError> {
        let app = self.manifest.app(id);
        app.ok_or_else(|| RuntimeError::UnknownApp(id.clone()))
    }

    /// The app of `instance`, whose window is opening or open.
    fn app_of(&self, instance: &InstanceId) -> Result<&App, RuntimeError> {
        let app = self.registry().app_of(instance).cloned();
        self.app(&app.ok_or_else(|| WindowError::UnknownInstance(instance.clone()))?)
    }

    /// The kind and key of the window of `instance`, an app's or a module's, opening or open:
    /// what the host names it by.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] for an instance with no window.
    pub fn window_key(&self, instance: &InstanceId) -> Result<(Kind, &AppKey), RuntimeError> {
        Ok(match self.owner_of(instance)? {
            Principal::App(app) => (Kind::App, &app.key),
            Principal::Module(loaded) => (Kind::Module, loaded.module.id.key()),
        })
    }

    /// The registry, held only for one statement at a time and never across a call to a port.
    fn registry(&self) -> MutexGuard<'_, WindowRegistry> {
        lock(&self.registry)
    }
}
