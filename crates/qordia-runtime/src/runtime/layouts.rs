//! Layouts: saving the desk, and opening it as it was.

use core::time::Duration;
use std::mem;

use qordia_core::{AppId, InstanceId, Limit, Timestamp, lock};
use qordia_types::workspace_event_v1::{WorkspaceEvent, WorkspaceEventType};
use qordia_types::workspace_v1::{SavedWindow, WorkspaceSnapshot};
use qordia_windows::{HostError, Monitor, Spot, Window, locate, restore};
use qordia_workspace::{Key, Layouts, UserKey, VERSION, check_value};
use serde_json::Value;

use super::Runtime;
use super::calls::{Answer, Reply};
use super::windows::Start;
use crate::error::{RuntimeError, to_platform_error};
use crate::events::Event;

/// How long pages have to give the state they keep when the desk is saved.
const SAVE_WAIT: Duration = Duration::from_millis(500);
/// How long windows have to finish opening or closing before the desk goes on without them.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);

/// A save of the desk that waits for its pages.
struct Save {
    user: UserKey,
    since: Timestamp,
    /// The workspace it becomes, and who hears of it. Without one, it is the last session.
    workspace: Option<(Key, Reply)>,
}

/// A layout that waits for the windows before it to close.
struct Next {
    user: UserKey,
    since: Timestamp,
    /// The layout, or `None` for the one a new session starts with.
    snapshot: Option<WorkspaceSnapshot>,
}

/// Where the desk's layout is.
#[derive(Default)]
enum Phase {
    /// No session has begun.
    #[default]
    Empty,
    /// The next layout waits.
    Waiting(Next),
    /// Its windows are about to open.
    Opening,
    /// It is open, and the session was last saved or opened then.
    Open(Timestamp),
}

/// What is under way for the desk's layout.
#[derive(Default)]
pub(super) struct Layout {
    phase: Phase,
    saves: Vec<Save>,
    /// Whether the session could not be saved the last time.
    failed: bool,
    quitting: bool,
}

impl Runtime {
    /// Saves the session, then ends the desk.
    pub fn quit(&self) {
        if let Some(user) = self.owner() {
            self.save(user, None);
        }
        // From here on, the desk ends once no save is under way.
        lock(&self.layout).quitting = true;
    }

    /// `save_workspace`.
    pub(super) fn save_workspace(&self, name: Key, reply: Reply) {
        match self.user() {
            Ok(user) => self.save(user, Some((name, reply))),
            Err(error) => reply(Err(to_platform_error(&error))),
        }
    }

    /// `restore_workspace`: closes every window, and then opens the workspace `name`.
    pub(super) fn restore_workspace(&self, name: &Key) -> Result<(), RuntimeError> {
        let user = self.user()?;
        let snapshot = self.workspace(user.clone(), name)?;
        self.open_layout(user, Some(snapshot));
        Ok(())
    }

    fn workspace(&self, user: UserKey, name: &Key) -> Result<WorkspaceSnapshot, RuntimeError> {
        let found = self.layouts(user).get(name)?;
        found.ok_or_else(|| RuntimeError::NoWorkspace(name.clone()))
    }

    /// `set_default_workspace`.
    pub(super) fn set_default_workspace(&self, name: Option<&Key>) -> Result<(), RuntimeError> {
        let (user, now) = (self.user()?, self.ports.clock.now());
        if let Some(name) = name {
            self.workspace(user.clone(), name)?;
        }
        self.layouts(user).set_default(name, now)?;
        Ok(())
    }

    /// `save_app_state`: what the window of `me` gets back when it is restored.
    pub(super) fn save_app_state(
        &self,
        me: &InstanceId,
        state: Value,
    ) -> Result<Answer, RuntimeError> {
        check_value(&state)?;
        if let Some(owned) = lock(&self.owned).get_mut(me) {
            owned.state = Some(state);
        }
        Ok(Answer::Passed)
    }

    /// `get_saved_state`.
    pub(super) fn saved_state(&self, me: &InstanceId) -> Answer {
        let owned = lock(&self.owned);
        Answer::Value(owned.get(me).and_then(|owned| owned.state.clone()))
    }

    /// The layouts of `user`.
    pub(super) fn layouts(&self, user: UserKey) -> Layouts<'_> {
        Layouts {
            documents: &self.documents,
            desk: &self.manifest.platform().id,
            user,
        }
    }

    /// Asks the pages of `user` for what they keep. The desk is saved once they had time to answer.
    pub(super) fn save(&self, user: UserKey, workspace: Option<(Key, Reply)>) {
        let audience = self.windows_of(&user, |_| true);
        let save = Save {
            user,
            since: self.ports.clock.now(),
            workspace,
        };
        let mut layout = lock(&self.layout);
        if let Err(error) = Limit::PendingSaves.check(layout.saves.len() + 1) {
            drop(layout);
            return self.end(save, Err(error.into()));
        }
        layout.saves.push(save);
        drop(layout);
        let event = Event::Workspace(WorkspaceEvent {
            type_: WorkspaceEventType::WorkspaceSaving,
        });
        self.ports.events.publish(&event, &audience);
    }

    /// Whether the desk is being saved.
    pub(super) fn is_saving(&self) -> bool {
        !lock(&self.layout).saves.is_empty()
    }

    /// Ends every save under way, as the windows are about to close.
    pub(super) fn end_saves(&self) {
        let saves = mem::take(&mut lock(&self.layout).saves);
        for save in saves {
            self.end(save, Err(RuntimeError::Unsettled));
        }
    }

    /// Closes every window, and then opens `snapshot`, or what a new session of `user` starts with.
    pub(super) fn open_layout(&self, user: UserKey, snapshot: Option<WorkspaceSnapshot>) {
        self.close_apps();
        lock(&self.layout).phase = Phase::Waiting(Next {
            user,
            since: self.ports.clock.now(),
            snapshot,
        });
    }

    /// Opens the layout that waits, if it need not wait any longer. Nobody holds the agent or the
    /// broker when they call this.
    pub(super) fn open_next(&self) {
        let Ok(user) = self.user() else { return };
        let now = self.ports.clock.now();
        let Some(next) = self.take_next(&user, now) else {
            return;
        };
        let opened = match next.snapshot {
            Some(snapshot) => self.restore(snapshot),
            None => self.open_first(user),
        };
        let mut layout = lock(&self.layout);
        // Another may wait by now.
        if matches!(layout.phase, Phase::Opening) {
            layout.phase = Phase::Open(now);
        }
        drop(layout);
        self.ports.host.show_launcher(!opened);
    }

    fn take_next(&self, user: &UserKey, now: Timestamp) -> Option<Next> {
        let ready = |next: &Next| {
            let late = now.saturating_since(next.since) >= SETTLE_TIMEOUT;
            next.user == *user && (late || !self.registry().is_closing())
        };
        let mut layout = lock(&self.layout);
        match mem::replace(&mut layout.phase, Phase::Opening) {
            Phase::Waiting(next) if ready(&next) => Some(next),
            phase => {
                layout.phase = phase;
                None
            }
        }
    }

    /// Opens what a new session of `user` starts with. Returns whether any window opens.
    fn open_first(&self, user: UserKey) -> bool {
        let team = self.manifest.state().workspace.as_ref();
        let failed = |error| tracing::warn!(%error, "cannot read a saved layout");
        let layouts = self.layouts(user);
        if layouts
            .choices(team, failed)
            .any(|snapshot| self.restore(snapshot))
        {
            return true;
        }
        self.agent().restore(Vec::new(), &[]);
        self.launch_start_workspace()
    }

    /// Opens the windows in `snapshot`, with what their channels held. Returns whether any opens.
    fn restore(&self, snapshot: WorkspaceSnapshot) -> bool {
        let reserved = snapshot.windows.into_iter().filter_map(|window| {
            let instance = self.reserve(&window);
            let failed =
                |error| tracing::warn!(%error, app = window.app_id, "cannot restore a window");
            let instance = instance.map_err(failed).ok()?;
            Some((window, instance))
        });
        let windows: Vec<(SavedWindow, InstanceId)> = reserved.collect();
        self.agent().restore(snapshot.channels, &windows);
        let monitors = self.ports.host.monitors();
        let opened = windows.into_iter().filter(|(window, instance)| {
            let opened = self.reopen(window, instance, &monitors);
            if let Err(error) = &opened {
                tracing::warn!(%error, app = window.app_id, "cannot restore a window");
                self.fdc3_gone(instance);
            }
            opened.is_ok()
        });
        opened.count() > 0
    }

    fn reserve(&self, window: &SavedWindow) -> Result<InstanceId, RuntimeError> {
        let app = self.app(&AppId::parse(&window.app_id)?)?;
        Ok(self.registry().reserve(&app.id, &*self.ports.ids)?)
    }

    fn reopen(
        &self,
        window: &SavedWindow,
        instance: &InstanceId,
        monitors: &[Monitor],
    ) -> Result<(), RuntimeError> {
        let app = self.app_of(instance)?;
        let place = restore(&window.monitor, &window.bounds, monitors);
        let start = Start {
            spot: place.map(|(corner, _)| Spot::Corner(corner)),
            size: place.map(|(_, size)| size),
            state: window.state.clone(),
        };
        self.open_window(app, instance, start)
    }

    /// Lets time pass for layouts.
    pub(super) fn layout_tick(&self) {
        self.autosave();
        self.finish_saves();
        let layout = lock(&self.layout);
        let quit = layout.quitting && layout.saves.is_empty();
        drop(layout);
        if quit {
            self.ports.host.quit();
        }
    }

    fn autosave(&self) {
        let Some(user) = self.owner() else { return };
        let now = self.ports.clock.now();
        let mut layout = lock(&self.layout);
        let idle = layout.saves.is_empty() && !layout.quitting;
        if let Phase::Open(last) = &mut layout.phase
            && now.saturating_since(*last) >= self.manifest.state().autosave
            && idle
        {
            *last = now;
            drop(layout);
            self.save(user, None);
        }
    }

    /// Does the saves whose pages had their time, once no window is opening or closing.
    fn finish_saves(&self) {
        let now = self.ports.clock.now();
        let settled = self.is_settled();
        let due: Vec<Save> = lock(&self.layout)
            .saves
            .extract_if(.., |save| {
                let wait = if settled { SAVE_WAIT } else { SETTLE_TIMEOUT };
                now.saturating_since(save.since) >= wait
            })
            .collect();
        for save in due {
            let saved = if settled {
                self.write(&save, now)
            } else {
                Err(RuntimeError::Unsettled)
            };
            self.end(save, saved);
        }
    }

    /// Tells whoever asked for `save` how it went.
    fn end(&self, save: Save, saved: Result<(), RuntimeError>) {
        if let Some((_, reply)) = save.workspace {
            let answer = saved.map(|()| Answer::Passed);
            return reply(answer.map_err(|error| to_platform_error(&error)));
        }
        let again = mem::replace(&mut lock(&self.layout).failed, saved.is_err());
        if let Err(error) = saved
            && !again
        {
            tracing::warn!(%error, "cannot save the session");
        }
    }

    fn write(&self, save: &Save, now: Timestamp) -> Result<(), RuntimeError> {
        let snapshot = self.snapshot(&save.user)?;
        if !self.is_settled() {
            // Windows began to close meanwhile, so some may be missing.
            return Err(RuntimeError::Unsettled);
        }
        let layouts = self.layouts(save.user.clone());
        match &save.workspace {
            Some((name, _)) => layouts.save(name, snapshot, now)?,
            None => layouts.save_session(snapshot, now)?,
        }
        Ok(())
    }

    /// The desk as it is, with the windows of `user`.
    fn snapshot(&self, user: &UserKey) -> Result<WorkspaceSnapshot, RuntimeError> {
        let monitors = self.ports.host.monitors();
        if monitors.is_empty() {
            return Err(HostError::Failed("there is no monitor".to_owned()).into());
        }
        let agent = self.agent();
        let open: Vec<Window> = self.registry().open_windows().collect();
        let owned = lock(&self.owned);
        let windows = open.into_iter().filter_map(|window| {
            let owned = owned.get(&window.instance);
            let owned = owned.filter(|owned| owned.user == *user)?;
            let (monitor, bounds) = locate(&window.state, &monitors)?;
            Some(SavedWindow {
                app_id: window.app.to_string(),
                instance_id: window.instance.to_string(),
                monitor,
                bounds,
                channel: agent.user_channel(&window.instance).map(str::to_owned),
                state: owned.state.clone(),
            })
        });
        Ok(WorkspaceSnapshot {
            schema_version: VERSION.into(),
            windows: windows.collect(),
            channels: agent.saved_channels(),
        })
    }

    /// Whether no window is opening or closing, and no layout is about to open.
    fn is_settled(&self) -> bool {
        matches!(lock(&self.layout).phase, Phase::Open(_)) && self.registry().is_settled()
    }
}
