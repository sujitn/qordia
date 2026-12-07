//! Module windows: one for each of the desk's modules while someone is signed in. Each starts
//! hidden and shows when its module asks, hides while the desk is locked, and closes once the
//! user has signed out. A window keeps the edge of the screen its module asks for only while it
//! shows. They have a registry of their own, so apps never see them.

use std::collections::BTreeSet;
use std::sync::MutexGuard;

use qordia_core::{AppId, InstanceId, lock};
use qordia_modules::{Loaded, ModuleId};
use qordia_permissions::Principal;
use qordia_types::ModuleInfo;
use qordia_types::choice_requested_v1::ChoiceApp;
use qordia_types::monitor_v1 as wire;
use qordia_types::windows_v1::WindowEventType;
use qordia_windows::{Change, Content, HostEvent, Kind, Size, Style, WindowRegistry, WindowSpec};

use super::Runtime;
use crate::error::RuntimeError;
use crate::reloading::Changed;

/// The module windows, opening, open or closing, and those their modules want shown.
#[derive(Default)]
pub(super) struct ModuleWindows {
    registry: WindowRegistry,
    shown: BTreeSet<InstanceId>,
}

impl Runtime {
    /// Opens a window for each module, for a new session. Nothing of the session before stays:
    /// the module windows still open close.
    pub(super) fn open_modules(&self) {
        self.close_modules();
        for loaded in self.modules.modules() {
            if let Err(error) = self.open_module(loaded) {
                let module = &loaded.module.id;
                tracing::warn!(%module, %error, "cannot open a module's window");
            }
        }
    }

    fn open_module(&self, loaded: &Loaded) -> Result<(), RuntimeError> {
        let app = loaded.module.id.app_id();
        let instance = self
            .module_windows()
            .registry
            .reserve(app, &*self.ports.ids)?;
        let asked = self.ports.host.open(spec(loaded, instance.clone()));
        if asked.is_err() {
            // A refused request gets no report from the host, so free the slot here.
            self.module_windows().registry.release(&instance)?;
        }
        Ok(asked?)
    }

    /// Shows the module windows their modules want shown, or hides them while nobody may use
    /// the desk.
    pub(super) fn show_modules(&self, usable: bool) {
        let shown: Vec<InstanceId> = self.module_windows().shown.iter().cloned().collect();
        for instance in &shown {
            if let Err(error) = self.show_module(instance, usable) {
                tracing::warn!(%instance, %error, "cannot show or hide a module's window");
            }
        }
    }

    /// Closes every module's window.
    pub(super) fn close_modules(&self) {
        let mut windows = self.module_windows();
        windows.shown.clear();
        let closing = windows.registry.close_all();
        drop(windows);
        self.edges_gone(&closing);
        self.close_windows(&closing);
    }

    /// `show_window`: the module whose window `me` is shows or hides it. While nobody may use
    /// the desk, it only notes whether to show it, for when someone may, and not the focus.
    pub(super) fn show_window(
        &self,
        me: &InstanceId,
        shown: bool,
        focus: bool,
    ) -> Result<(), RuntimeError> {
        let mut windows = self.module_windows();
        if windows.registry.closes(me) {
            return Ok(());
        }
        if shown {
            windows.shown.insert(me.clone());
        } else {
            windows.shown.remove(me);
        }
        drop(windows);
        if !shown {
            self.recheck_keyboard();
        }
        if self.user().is_err() {
            return Ok(());
        }
        self.show_module(me, shown)?;
        if shown && focus {
            self.ports.host.focus(me)?;
        }
        Ok(())
    }

    /// On a desk started with `--dev`, loads the window of each module whose script or manifest
    /// has changed on disk again.
    pub(super) fn reload_modules(&self) {
        let Some(reloading) = &self.reloading else {
            return;
        };
        // A module's page cannot start while nobody may use the desk, so changes wait till then.
        if self.user().is_err() {
            return;
        }
        for Changed {
            module,
            main,
            manifest,
        } in reloading.changed()
        {
            if manifest {
                tracing::warn!(%module, "a module's manifest changed: start the desk again to apply it");
                let detail = format!("{module}: its manifest applies once the desk starts again");
                self.record(None, "module.changed", &detail);
            }
            if main {
                self.reload_module(&module);
            }
        }
    }

    /// Loads each window of `module` again, hidden, as a new page starts.
    fn reload_module(&self, module: &ModuleId) {
        for instance in self.module_instances(|loaded| &loaded.module.id == module) {
            let reloaded = self.show_window(&instance, false, false);
            match reloaded.and_then(|()| Ok(self.ports.host.reload(&instance)?)) {
                Ok(()) => {
                    tracing::info!(%module, %instance, "reloading a module's window, as it changed");
                    self.record(Some(&instance), "module.reloaded", module.as_str());
                }
                Err(error) => tracing::warn!(%instance, %error, "cannot reload a module's window"),
            }
        }
    }

    /// The module whose window `instance` is, if it is a module's.
    pub(super) fn module_of(&self, instance: &InstanceId) -> Option<&Loaded> {
        let windows = self.module_windows();
        let app = windows.registry.app_of(instance)?;
        self.module_by(app)
    }

    /// The windows of the modules that `picks` accepts, except those closing.
    pub(super) fn module_instances(&self, picks: impl Fn(&Loaded) -> bool) -> Vec<InstanceId> {
        let windows = self.module_windows();
        let registry = &windows.registry;
        let open = registry
            .instances()
            .filter(|(instance, _)| !registry.closes(instance));
        let picked = open.filter(|(_, app)| self.module_by(app).is_some_and(&picks));
        picked.map(|(instance, _)| instance.clone()).collect()
    }

    /// The app id FDC3 knows the window of `instance` by: its module's id, or its app's.
    pub(super) fn fdc3_app_of(&self, instance: &InstanceId) -> Result<AppId, RuntimeError> {
        Ok(match self.owner_of(instance)? {
            Principal::App(app) => app.id.clone(),
            Principal::Module(loaded) => loaded.module.id.app_id().clone(),
        })
    }

    /// The page of `instance` has gone: it loads another page, or its window closed. What it
    /// waits for, answers or handles as a module stops; see [`Runtime::choices_left`],
    /// [`Runtime::listen_notifications`], [`Runtime::commands_left`] and
    /// [`Runtime::interceptors_left`].
    pub fn page_left(&self, instance: &InstanceId) {
        self.listen_notifications(instance, false);
        self.choices_left(instance);
        self.commands_left(instance);
        self.interceptors_left(instance);
        self.edge_left(instance);
    }

    /// The module or app whose window `instance` is, opening or open.
    pub(super) fn owner_of(&self, instance: &InstanceId) -> Result<Principal<'_>, RuntimeError> {
        match self.module_of(instance) {
            Some(loaded) => Ok(Principal::Module(loaded)),
            None => Ok(Principal::App(self.app_of(instance)?)),
        }
    }

    /// Applies a host report about a module's window. False when it is about another window.
    /// A module whose window has closed or never opened stays down until the next sign-in.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] for a report that cannot be, which changes nothing.
    pub(super) fn on_module_event(&self, event: &HostEvent) -> Result<bool, RuntimeError> {
        let instance = event.instance();
        let mut windows = self.module_windows();
        if windows.registry.app_of(instance).is_none() {
            return Ok(false);
        }
        if matches!(event, HostEvent::CloseRequested(_)) {
            drop(windows);
            // As when its module closes it, so the module goes on.
            self.show_window(instance, false, false)?;
            self.choices_closed(instance);
            return Ok(true);
        }
        let over = windows.registry.closes(instance);
        let change = windows.registry.apply(event)?;
        let gone = matches!(
            change,
            Change::Failed(_) | Change::Event(WindowEventType::AppClosed, _)
        );
        if gone {
            windows.shown.remove(instance);
        }
        drop(windows);
        if gone {
            self.edges_gone([instance]);
        }
        if let HostEvent::OpenFailed { reason, .. } = event {
            tracing::warn!(%instance, %reason, "a module's window did not open");
        }
        match change {
            Change::Event(WindowEventType::AppLaunched, _) if over => {
                self.close_windows(core::slice::from_ref(instance));
            }
            _ if gone => self.fdc3_gone(instance),
            _ => {}
        }
        Ok(true)
    }

    /// Whether the window of `instance` is a module's, which its module shows.
    pub(super) fn module_shows(&self, instance: &InstanceId) -> bool {
        self.module_windows().shown.contains(instance)
    }

    /// The monitors as the module window `me` sees them, at its own scale, or at the primary
    /// monitor's until it has opened.
    pub(super) fn monitors_seen_by(&self, me: &InstanceId) -> Vec<wire::Monitor> {
        let monitors = self.known_monitors();
        let opened = self.module_windows().registry.window(me).ok();
        let primary = monitors.first().map(|monitor| monitor.dpi);
        let Some(dpi) = opened.map(|window| window.state.corner.dpi).or(primary) else {
            return Vec::new();
        };
        monitors
            .iter()
            .map(|monitor| monitor.seen_at(dpi))
            .collect()
    }

    fn module_by(&self, app: &AppId) -> Option<&Loaded> {
        let mut modules = self.modules.modules().iter();
        modules.find(|loaded| loaded.module.id.app_id() == app)
    }

    /// The module windows, held only to read or write them, never with the app windows' registry
    /// nor across a call to a port.
    fn module_windows(&self) -> MutexGuard<'_, ModuleWindows> {
        lock(&self.module_windows)
    }
}

/// The window of `loaded`, as `instance`. The host makes its page, which runs the module's
/// script.
fn spec(loaded: &Loaded, instance: InstanceId) -> WindowSpec {
    let module = &loaded.module;
    let window = module.window;
    WindowSpec {
        kind: Kind::Module,
        app: module.id.app_id().clone(),
        instance,
        key: module.id.key().clone(),
        title: module.title.clone(),
        content: Content::Bundle {
            path: "/".to_owned(),
        },
        spot: None,
        size: window.map_or(Size::DEFAULT, |window| window.size),
        resizable: window.is_none_or(|window| window.resizable),
        focusable: window.is_none_or(|window| window.focusable),
        style: window.map_or(Style::NORMAL, |window| window.style),
    }
}

/// What a module's page learns of its module.
pub(super) fn module_info(loaded: &Loaded) -> ModuleInfo {
    let module = &loaded.module;
    ModuleInfo {
        id: module.id.to_string(),
        version: module.version.to_string(),
        title: module.title.clone(),
        permissions: loaded.granted.iter().copied().collect(),
    }
}

/// The app or module `who`, as people know it.
pub(super) fn known_as(who: Principal<'_>) -> ChoiceApp {
    match who {
        Principal::App(app) => ChoiceApp {
            app_id: app.id.to_string(),
            title: app.title.clone(),
        },
        Principal::Module(loaded) => ChoiceApp {
            app_id: loaded.module.id.to_string(),
            title: loaded.module.title.clone(),
        },
    }
}
