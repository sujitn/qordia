//! Saving the desk, for its next start or as a workspace.

use core::time::Duration;
use std::mem;

use qordia_core::{InstanceId, Limit, Timestamp, lock};
use qordia_types::workspace_event_v1::{WorkspaceEvent, WorkspaceEventType};
use qordia_types::workspace_v1::{SavedWindow, WorkspaceSnapshot};
use qordia_windows::{HostError, Window, locate};
use qordia_workspace::{Key, UserKey, VERSION, check_value};
use serde_json::Value;

use super::Runtime;
use super::answers::{Answer, Reply};
use super::layouts::{Phase, SETTLE_TIMEOUT};
use crate::error::{RuntimeError, to_platform_error};
use crate::events::Event;

/// How long pages have to give the state they keep when the desk is saved.
const SAVE_WAIT: Duration = Duration::from_millis(500);
/// A save of the desk that waits for its pages.
pub(super) struct Save {
    user: UserKey,
    since: Timestamp,
    /// The workspace it becomes, and who hears of it. Without one, it is the last session.
    workspace: Option<(Key, Reply)>,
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
        self.announce(&event, &audience);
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
        // Not the monitors seen last: windows on one that has gone would be left out. The next
        // save tries again.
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
