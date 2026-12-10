//! App windows: opening them, the calls that wait for one to open, and what the host reports,
//! for the apps that may hear of it.

use core::time::Duration;
use std::collections::BTreeSet;
use std::sync::MutexGuard;

use qordia_audit::Event as Audited;
use qordia_core::{AppId, InstanceId, Limit, Timestamp, lock};
use qordia_manifest::{App, AppSource};
use qordia_permissions::{Principal, check_window};
use qordia_types::windows_v1::{WindowEvent, WindowEventType, WindowInfo};
use qordia_windows::{
    Change, Content, HostEvent, Kind, Size, Spot, Style, Window, WindowError, WindowSpec,
};
use qordia_workspace::UserKey;
use serde_json::Value;

use super::Runtime;
use super::answers::{Answer, Reply};
use crate::error::{RuntimeError, to_platform_error};
use crate::events::Event;

/// How long a call waits for a window to open.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);

/// What a new window starts with. What is missing comes from the window system and the manifest.
#[derive(Debug, Default)]
pub(super) struct Start {
    pub(super) spot: Option<Spot>,
    pub(super) size: Option<Size>,
    /// What its app kept when it was saved.
    pub(super) state: Option<Value>,
}

/// What belongs to an app window.
pub(super) struct Owned {
    /// Whose session it opened in.
    pub(super) user: UserKey,
    /// What its app keeps for when it is restored.
    pub(super) state: Option<Value>,
    /// When the desk asked for it, until its page first joins the agent.
    pub(super) asked: Option<Timestamp>,
}

/// A call to describe a window that is still opening.
pub(super) struct Waiting {
    instance: InstanceId,
    reply: Reply,
    since: Timestamp,
}

impl Runtime {
    /// Reserves an instance of `app` and asks the host for its window.
    pub(super) fn launch(&self, app: &AppId, start: Start) -> Result<InstanceId, RuntimeError> {
        let app = self.app(app)?;
        let instance = self.registry().reserve(&app.id, &*self.ports.ids)?;
        self.open_window(app, &instance, start)?;
        Ok(instance)
    }

    /// Asks the host for the window of `instance`, reserved for `app`, unless the desk is locked or a
    /// layout waits.
    pub(super) fn open_window(
        &self,
        app: &App,
        instance: &InstanceId,
        start: Start,
    ) -> Result<(), RuntimeError> {
        let spec = WindowSpec {
            kind: Kind::App,
            app: app.id.clone(),
            instance: instance.clone(),
            key: app.key.clone(),
            title: app.title.clone(),
            content: content(&app.source),
            spot: start.spot,
            size: start.size.unwrap_or(app.size),
            resizable: app.resizable,
            focusable: true,
            style: Style::NORMAL,
        };
        let asked = self.user().and_then(|user| {
            if self.is_layout_due() {
                return Err(RuntimeError::Unsettled);
            }
            let state = start.state;
            let owned = Owned {
                user,
                state,
                asked: Some(self.ports.clock.now()),
            };
            lock(&self.owned).insert(instance.clone(), owned);
            Ok(self.ports.host.open(spec)?)
        });
        if asked.is_err() {
            // A refused request gets no report from the host, so free the slot here.
            lock(&self.owned).remove(instance);
            self.registry().release(instance)?;
        }
        asked
    }

    /// The open app windows `who` may control.
    pub(super) fn windows_for(&self, who: Principal<'_>) -> Result<Vec<WindowInfo>, RuntimeError> {
        let mine: Vec<Window> = self
            .registry()
            .open_windows()
            .filter(|w| check_window(who, &w.app).is_ok())
            .collect();
        self.window_infos(&mine)
    }

    /// The windows as apps see them, each with its app's user channel. Takes the agent, so the
    /// registry must not be held.
    pub(super) fn window_infos(&self, windows: &[Window]) -> Result<Vec<WindowInfo>, RuntimeError> {
        let agent = self.agent();
        let channels: Vec<Option<String>> = windows
            .iter()
            .map(|w| agent.user_channel(&w.instance).map(str::to_owned))
            .collect();
        drop(agent);
        let described = windows.iter().zip(channels);
        described
            .map(|(window, channel)| self.info(window, channel))
            .collect()
    }

    /// The window as apps see it. `channel` is its app's user channel, which the caller reads
    /// first, with [`Runtime::channel_of`].
    fn info(&self, window: &Window, channel: Option<String>) -> Result<WindowInfo, RuntimeError> {
        Ok(WindowInfo {
            instance_id: window.instance.to_string(),
            app_id: window.app.to_string(),
            title: self.app(&window.app)?.title.clone(),
            position: window.state.corner.position().into(),
            size: window.state.size.into(),
            focused: window.state.focused,
            channel,
        })
    }

    /// The user channel of the app in the window of `instance`. It takes the agent, so never
    /// while the registry is held.
    fn channel_of(&self, instance: &InstanceId) -> Option<String> {
        self.agent().user_channel(instance).map(str::to_owned)
    }

    /// Tells those who may control them that the windows of `instances` are on another user
    /// channel, or on none. One still opening tells its channel once it opens.
    pub(super) fn channels_changed(&self, instances: &[InstanceId]) {
        for instance in instances {
            let window = self.registry().window(instance);
            if let Ok(window) = window
                && let Err(error) = self.publish(WindowEventType::WindowChannelChanged, &window)
            {
                tracing::warn!(%instance, %error, "cannot tell of a window's channel");
            }
        }
    }

    /// Gives `reply` the window of `instance`, once it is open.
    pub(super) fn describe(&self, instance: InstanceId, reply: Reply) {
        let since = self.ports.clock.now();
        let call = Waiting {
            instance,
            reply,
            since,
        };
        let mut waiting = self.waiting();
        // Read with the waiting calls held, so a window that opens meanwhile is seen here or
        // finds the call waiting.
        let window = match self.registry().window(&call.instance) {
            Err(WindowError::StillOpening(_)) => {
                let others = waiting.iter().filter(|w| w.instance == call.instance);
                match Limit::CallsPerOpeningWindow.check(others.count() + 1) {
                    Ok(()) => return waiting.push(call),
                    Err(full) => Err(full.into()),
                }
            }
            known => known.map_err(RuntimeError::from),
        };
        drop(waiting);
        self.answer(call, window);
    }

    /// Answers the waiting calls that are `done`, with their window or why there is none.
    fn resume(&self, done: impl Fn(&Waiting) -> bool, window: &Result<Window, RuntimeError>) {
        let done: Vec<Waiting> = self.waiting().extract_if(.., |call| done(call)).collect();
        for call in done {
            self.answer(call, window.clone());
        }
    }

    fn answer(&self, call: Waiting, window: Result<Window, RuntimeError>) {
        let info = window.and_then(|window| {
            let channel = self.channel_of(&window.instance);
            self.info(&window, channel)
        });
        let answer = info.map(Answer::Window);
        (call.reply)(answer.map_err(|error| to_platform_error(&error)));
    }

    /// Fails the calls that have waited too long for their window to open.
    pub(super) fn expire_waiting(&self) {
        let now = self.ports.clock.now();
        self.resume(
            |call| now.saturating_since(call.since) >= OPEN_TIMEOUT,
            &Err(RuntimeError::OpenTimeout),
        );
    }

    /// Applies a host report. The apps that may control the window hear of it, calls that
    /// waited for it go on, a window that closed or failed to open leaves the desktop agent,
    /// and the desk has its hotkeys while one of its windows has the keyboard.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Window`] for a report that contradicts the registry.
    pub fn on_host_event(&self, event: &HostEvent) -> Result<(), RuntimeError> {
        let applied = self.apply(event);
        match event {
            HostEvent::Focused { instance, focused } => self.keyboard_moved(instance, *focused),
            HostEvent::Opened { instance, state } if state.focused => {
                self.keyboard_moved(instance, true);
            }
            HostEvent::Closed(instance) => self.keyboard_moved(instance, false),
            _ => {}
        }
        applied
    }

    fn apply(&self, event: &HostEvent) -> Result<(), RuntimeError> {
        if self.on_module_event(event)? {
            return Ok(());
        }
        let change = self.registry().apply(event)?;
        match change {
            Change::Event(what, window) => {
                let (app, instance) = (&window.app, &window.instance);
                match what {
                    WindowEventType::AppLaunched => {
                        self.ports
                            .audit
                            .record(&Audited::AppLaunched(app, instance));
                    }
                    WindowEventType::AppClosed => {
                        self.ports.audit.record(&Audited::AppClosed(app, instance));
                        self.gone(instance);
                    }
                    _ => {}
                }
                self.publish(what, &window)?;
                if what == WindowEventType::AppLaunched {
                    let opened = window.instance.clone();
                    self.close_if_over(&opened);
                    self.resume(|call| call.instance == opened, &Ok(window));
                }
            }
            Change::Failed(instance) => {
                self.gone(&instance);
                let error = match event {
                    HostEvent::OpenFailed { reason, .. } => reason.clone().into(),
                    _ => RuntimeError::NeverOpened,
                };
                self.resume(|call| call.instance == instance, &Err(error));
            }
            Change::Ignored => {}
        }
        self.open_next();
        Ok(())
    }

    /// The window of `instance` has closed, or never opened.
    fn gone(&self, instance: &InstanceId) {
        lock(&self.owned).remove(instance);
        self.fdc3_gone(instance);
    }

    /// Tells every instance whose app or module may control `window` what happened to it.
    fn publish(&self, what: WindowEventType, window: &Window) -> Result<(), RuntimeError> {
        let channel = self.channel_of(&window.instance);
        let event = Event::Window(WindowEvent {
            type_: what,
            window: self.info(window, channel)?,
        });
        let audience = self.audience(|who| check_window(who, &window.app).is_ok());
        self.announce(&event, &audience);
        Ok(())
    }

    /// Every window of the apps and modules that `picks` accepts, except module windows closing.
    pub(super) fn audience(&self, picks: impl Fn(Principal<'_>) -> bool) -> Vec<InstanceId> {
        let mut audience = self.instances_of(|app| picks(app.into()));
        audience.extend(self.module_instances(|loaded| picks(Principal::Module(loaded))));
        audience
    }

    /// Every instance of the apps that `picks` accepts.
    pub(super) fn instances_of(&self, picks: impl Fn(&App) -> bool) -> Vec<InstanceId> {
        let apps = self.manifest.apps().iter().filter(|app| picks(app));
        let picked: BTreeSet<&AppId> = apps.map(|app| &app.id).collect();
        let registry = self.registry();
        let instances = registry.instances().filter(|(_, app)| picked.contains(app));
        instances.map(|(instance, _)| instance.clone()).collect()
    }

    /// Every instance of `user`'s, of the apps that `picks` accepts.
    pub(super) fn windows_of(
        &self,
        user: &UserKey,
        picks: impl Fn(&App) -> bool,
    ) -> Vec<InstanceId> {
        let mut instances = self.instances_of(picks);
        let owned = lock(&self.owned);
        instances.retain(|instance| owned.get(instance).is_some_and(|o| o.user == *user));
        instances
    }

    /// The calls waiting for a window to open. The registry may be read while they are held,
    /// but they are never taken while the registry is, nor held across a call to a port or a
    /// reply.
    fn waiting(&self) -> MutexGuard<'_, Vec<Waiting>> {
        lock(&self.waiting)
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
