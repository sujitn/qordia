//! One running desk and its use cases: what pages call, app windows, and the desktop agent.

mod calls;
mod choices;
mod fdc3;
mod windows;

use std::sync::{Arc, Mutex, MutexGuard};

use core::time::Duration;
use qordia_core::{AppId, Clock, IdGen, InstanceId, lock};
use qordia_fdc3::{Agent, Directory, Transport};
use qordia_manifest::{App, Manifest};
use qordia_permissions::Access;
use qordia_windows::{WindowError, WindowHost, WindowRegistry};

pub use calls::{Answer, AppSummary, Caller, Reply};
pub use choices::IntentChoice;

use crate::error::RuntimeError;
use crate::events::EventSink;
use windows::{Placement, Waiting};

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
    /// The time, for the desktop agent's timeouts and message timestamps.
    pub clock: Arc<dyn Clock>,
}

/// One running desk: its manifest, its windows, its FDC3 desktop agent and the ports it works
/// through.
pub struct Runtime {
    manifest: Manifest,
    registry: Mutex<WindowRegistry>,
    agent: Mutex<Agent>,
    waiting: Mutex<Vec<Waiting>>,
    ports: Ports,
}

impl Runtime {
    /// A runtime for `manifest` with no windows open.
    #[must_use]
    pub fn new(manifest: Manifest, ports: Ports) -> Self {
        let agent = Agent::new(Directory::new(&manifest));
        Self {
            manifest,
            registry: Mutex::new(WindowRegistry::new()),
            agent: Mutex::new(agent),
            waiting: Mutex::new(Vec::new()),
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
    /// [`RuntimeError::UnknownApp`] for an app not in the manifest, [`RuntimeError::Window`]
    /// at a window cap, and [`RuntimeError::Host`] when the host refuses the request.
    pub fn launch_app(&self, app: &AppId) -> Result<InstanceId, RuntimeError> {
        self.launch(app, Placement::default())
    }

    /// Launches every app of the start workspace, in order. A failure does not stop the
    /// others; the failures are returned.
    #[must_use]
    pub fn launch_start_workspace(&self) -> Vec<RuntimeError> {
        let Some(workspace) = self.manifest.start_workspace() else {
            return Vec::new();
        };
        let apps = workspace.apps.iter();
        apps.filter_map(|app| self.launch_app(app).err()).collect()
    }

    /// Lets time pass, which fails what has waited too long. The host calls it every [`TICK`].
    pub fn tick(&self) {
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
