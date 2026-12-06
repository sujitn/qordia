//! One running desk and its use cases: what pages call, app windows, and the desktop agent.

mod calls;
mod choices;
mod fdc3;
mod layouts;
mod monitors;
mod saving;
mod session;
mod state;
mod sync;
mod windows;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use core::time::Duration;
use qordia_auth::{Broker, Browser, Entropy, IdpClient, Presence, SecretStore};
use qordia_core::{AppId, Clock, IdGen, InstanceId, lock};
use qordia_fdc3::{Agent, Directory, Transport};
use qordia_manifest::{App, Manifest};
use qordia_permissions::Access;
use qordia_windows::{WindowError, WindowHost, WindowRegistry};
use qordia_workspace::{Documents, StateStore};

pub use calls::{Answer, AppSummary, Caller, Reply};
pub use choices::IntentChoice;

use crate::error::RuntimeError;
use crate::events::EventSink;
use crate::state::StateSync;
use layouts::Layout;
use monitors::Monitors;
use session::Session;
use windows::{Owned, Start, Waiting};

/// How often the host lets time pass, with [`Runtime::tick`]. A wait times out at most this
/// long after its deadline.
pub const TICK: Duration = Duration::from_millis(500);

/// The adapters the runtime drives. Shared, so the composition root can keep a handle.
pub struct Ports {
    /// Opens and closes windows.
    pub host: Arc<dyn WindowHost>,
    /// Source of instance ids.
    pub ids: Arc<dyn IdGen>,
    /// Where events go.
    pub events: Arc<dyn EventSink>,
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
}

/// One running desk: its manifest, its windows, its FDC3 desktop agent and the ports it works
/// through.
pub struct Runtime {
    manifest: Manifest,
    registry: Mutex<WindowRegistry>,
    agent: Mutex<Agent>,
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
    /// Whether the secret store still has a session that is over. Changes with the broker held.
    uncleared: AtomicBool,
    /// Layouts and state.
    documents: Documents,
    ports: Ports,
}

impl Runtime {
    /// A runtime for `manifest` with no windows open.
    #[must_use]
    pub fn new(manifest: Manifest, ports: Ports) -> Self {
        let agent = Agent::new(Directory::new(&manifest, []));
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
            registry: Mutex::new(WindowRegistry::new()),
            agent: Mutex::new(agent),
            waiting: Mutex::new(Vec::new()),
            session: Mutex::new(Session::new(broker.as_ref())),
            broker: broker.map(Mutex::new),
            owned: Mutex::new(BTreeMap::new()),
            layout: Mutex::new(Layout::default()),
            monitors: Mutex::new(Monitors::default()),
            telling: Mutex::new(()),
            uncleared: AtomicBool::new(false),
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
        self.manifest
            .apps()
            .iter()
            .map(qordia_permissions::decide)
            .collect()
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
        self.fdc3_tick();
        self.expire_waiting();
    }

    /// The manifest's app `id`.
    fn app(&self, id: &AppId) -> Result<&App, RuntimeError> {
        let app = self.manifest.app(id);
        app.ok_or_else(|| RuntimeError::UnknownApp(id.clone()))
    }

    /// The app of `instance`, whose window is opening or open.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] for an instance with no window.
    pub fn app_of(&self, instance: &InstanceId) -> Result<&App, RuntimeError> {
        let app = self.registry().app_of(instance).cloned();
        self.app(&app.ok_or_else(|| WindowError::UnknownInstance(instance.clone()))?)
    }

    /// The registry, held only for one statement at a time and never across a call to a port.
    fn registry(&self) -> MutexGuard<'_, WindowRegistry> {
        lock(&self.registry)
    }
}
