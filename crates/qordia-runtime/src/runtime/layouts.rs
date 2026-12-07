//! Layouts: opening the desk as it was.

use core::time::Duration;
use std::mem;

use qordia_core::{AppId, InstanceId, Timestamp, lock};
use qordia_permissions::Command;
use qordia_types::workspace_v1::{SavedWindow, WorkspaceSnapshot};
use qordia_windows::{Monitor, Spot, restore};
use qordia_workspace::{Key, Layouts, UserKey};

use super::Runtime;
use super::answers::Answer;
use super::calls::need;
use super::saving::Save;
use super::windows::Start;
use crate::error::RuntimeError;

/// How long windows have to finish opening or closing before the desk goes on without them.
pub(super) const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);

/// A layout that waits for the windows before it to close.
pub(super) struct Next {
    user: UserKey,
    since: Timestamp,
    /// The layout, or `None` for the one a new session starts with.
    snapshot: Option<WorkspaceSnapshot>,
    /// Whether it may come with the first sync, as the user is new to this computer.
    syncs: bool,
}

/// Where the desk's layout is.
#[derive(Default)]
pub(super) enum Phase {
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
    pub(super) phase: Phase,
    pub(super) saves: Vec<Save>,
    /// Whether the session could not be saved the last time.
    pub(super) failed: bool,
    pub(super) quitting: bool,
}

impl Runtime {
    /// The calls about workspaces, most of them about `name`.
    pub(super) fn run_workspaces(
        &self,
        command: Command,
        name: Option<Key>,
    ) -> Result<Answer, RuntimeError> {
        match command {
            Command::ListWorkspaces => {
                return Ok(Answer::Workspaces(self.layouts(self.user()?).list()?));
            }
            Command::RestoreWorkspace => self.restore_workspace(&need(name, "name")?)?,
            Command::DeleteWorkspace => self.layouts(self.user()?).remove(&need(name, "name")?)?,
            Command::SetDefaultWorkspace => self.set_default_workspace(name.as_ref())?,
            other => {
                let why = format!("`{}` is not a call", other.name());
                return Err(RuntimeError::BadCall(why));
            }
        }
        Ok(Answer::Passed)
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

    /// Closes every window, and then opens `snapshot`, or what a new session of `user` starts with.
    pub(super) fn open_layout(&self, user: UserKey, snapshot: Option<WorkspaceSnapshot>) {
        self.close_apps();
        let is_new = || matches!(self.layouts(user.clone()).has_session(), Ok(false));
        let syncs = snapshot.is_none() && self.ports.sync.is_some() && is_new();
        lock(&self.layout).phase = Phase::Waiting(Next {
            user,
            since: self.ports.clock.now(),
            snapshot,
            syncs,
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
        match next.snapshot {
            Some(snapshot) => {
                self.restore(snapshot);
            }
            None => self.open_first(user),
        }
        let mut layout = lock(&self.layout);
        // Another may wait by now.
        if matches!(layout.phase, Phase::Opening) {
            layout.phase = Phase::Open(now);
        }
        drop(layout);
        self.ports.host.show_sign_in(false);
    }

    fn take_next(&self, user: &UserKey, now: Timestamp) -> Option<Next> {
        let ready = |next: &Next| {
            let late = now.saturating_since(next.since) >= SETTLE_TIMEOUT;
            next.user == *user && (late || !(next.syncs || self.registry().is_closing()))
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

    /// Whether a layout waits. A window that opened now would be in its way.
    pub(super) fn is_layout_due(&self) -> bool {
        matches!(lock(&self.layout).phase, Phase::Waiting(_))
    }

    /// Opens the layout that waits for the first sync of `user`, if one does.
    pub(super) fn synced(&self, user: &UserKey) {
        if let Phase::Waiting(next) = &mut lock(&self.layout).phase
            && next.user == *user
        {
            next.syncs = false;
        }
        self.open_next();
    }

    /// Opens what a new session of `user` starts with: the first saved layout that opens a
    /// window, otherwise the start workspace.
    fn open_first(&self, user: UserKey) {
        let team = self.manifest.state().workspace.as_ref();
        let failed = |error| tracing::warn!(%error, "cannot read a saved layout");
        let layouts = self.layouts(user);
        if layouts
            .choices(team, failed)
            .any(|snapshot| self.restore(snapshot))
        {
            return;
        }
        self.agent().restore(Vec::new(), &[]);
        self.launch_start_workspace();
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
}
