//! The use cases: launch an app, close it, and keep the registry in step with what the
//! window host reports.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use qordia_core::{AppId, IdGen, InstanceId};
use qordia_manifest::{AppSource, Manifest};
use qordia_permissions::Access;
use qordia_windows::{Change, Content, HostEvent, WindowHost, WindowRegistry, WindowSpec};

use crate::error::RuntimeError;
use crate::events::{Event, EventSink};

/// The adapters the runtime drives. Shared, so the composition root can keep a handle.
pub struct Ports {
    /// Opens and closes windows.
    pub host: Arc<dyn WindowHost>,
    /// Source of instance ids.
    pub ids: Arc<dyn IdGen>,
    /// Where events go.
    pub events: Arc<dyn EventSink>,
}

/// One running desk: its manifest, its windows and the ports it works through.
pub struct Runtime {
    manifest: Manifest,
    registry: Mutex<WindowRegistry>,
    ports: Ports,
}

impl Runtime {
    /// A runtime for `manifest` with no windows open.
    #[must_use]
    pub fn new(manifest: Manifest, ports: Ports) -> Self {
        Self {
            manifest,
            registry: Mutex::new(WindowRegistry::new()),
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

    /// `LaunchApp`: reserves an instance of `app` and asks the host for its window. The
    /// window counts as launched once the host reports it opened.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::UnknownApp`] for an app not in the manifest, [`RuntimeError::Window`]
    /// at a window cap, and [`RuntimeError::Host`] when the host refuses the request.
    pub fn launch_app(&self, app: &AppId) -> Result<InstanceId, RuntimeError> {
        let app = self
            .manifest
            .app(app)
            .ok_or_else(|| RuntimeError::UnknownApp(app.clone()))?;
        let instance = self.registry().reserve(&app.id, &*self.ports.ids)?;
        let spec = WindowSpec {
            instance: instance.clone(),
            key: app.key.clone(),
            title: app.title.clone(),
            content: content(&app.source),
            size: app.size,
            resizable: app.resizable,
        };
        if let Err(error) = self.ports.host.open(spec) {
            // A refused request gets no report from the host, so free the slot here.
            self.registry().release(&instance)?;
            return Err(error.into());
        }
        Ok(instance)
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

    /// `CloseApp`: asks the host to close the window of `instance`. The window counts as
    /// closed once the host reports it gone.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] when no such window is open (or it is still opening), and
    /// [`RuntimeError::Host`] when the host refuses the request.
    pub fn close_app(&self, instance: &InstanceId) -> Result<(), RuntimeError> {
        self.registry().closable(instance)?;
        self.ports.host.close(instance)?;
        Ok(())
    }

    /// Applies a host report and publishes `app.launched` or `app.closed` when one follows.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] for a report that contradicts the registry.
    pub fn on_host_event(&self, event: &HostEvent) -> Result<(), RuntimeError> {
        let change = self.registry().apply(event)?;
        let published = match change {
            Change::Launched { app, instance } => Event::AppLaunched { app, instance },
            Change::Closed { app, instance } => Event::AppClosed { app, instance },
            Change::Failed { .. } | Change::Ignored => return Ok(()),
        };
        self.ports.events.publish(&published);
        Ok(())
    }

    /// The registry, held only for one statement at a time and never across a call to a port.
    /// No code here panics while holding it, so a poisoned lock still holds consistent state.
    fn registry(&self) -> MutexGuard<'_, WindowRegistry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn content(source: &AppSource) -> Content {
    match source {
        AppSource::Remote(url) => Content::Remote(url.clone()),
        AppSource::Bundle { entry, .. } => Content::Bundle {
            path: entry.clone(),
        },
    }
}
