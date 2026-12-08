//! What a desk started with `--dev` shows a developer: its windows, modules and FDC3 agent as
//! they are, and what happened lately.

use qordia_core::{InstanceId, lock};
use qordia_fdc3::{Agent, Input, Rejection, summary};
use qordia_types::ModuleInfo;
use qordia_types::desk_snapshot_v1::{DeskSnapshot, InspectedModule};
use qordia_windows::Window;

use super::Runtime;
use super::modules::module_info;
use crate::activity::Activity;
use crate::error::RuntimeError;
use crate::events::Event;
use crate::reloading::Reloading;

/// How many instances an event's entry names before it counts the rest.
const NAMED: usize = 4;

/// An input to the agent as the activity tells it: the instance it came from or is about, what
/// it was, and what about.
pub(super) type Noted = (InstanceId, String, String);

impl Runtime {
    /// Lets a module granted `desk.inspect` inspect the desk, notes what happens on it, and
    /// reloads the window of a module on this computer when the module changes, when `dev` is
    /// set: for a desk started with `--dev`, as the same runtime runs every desk.
    #[must_use]
    pub fn with_dev(mut self, dev: bool) -> Self {
        self.activity = dev.then(Activity::default);
        self.reloading = dev.then(|| Reloading::new(self.modules.modules()));
        self
    }

    /// What the desk is doing, for a module granted `desk.inspect`.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::NotDev`] on a desk not started with `--dev`, and
    /// [`AuthError::NotSignedIn`](qordia_auth::AuthError::NotSignedIn) while nobody is signed
    /// in.
    pub(super) fn inspect_desk(&self) -> Result<DeskSnapshot, RuntimeError> {
        let Some(activity) = &self.activity else {
            return Err(RuntimeError::NotDev);
        };
        self.user()?;
        // Each lock alone, and let go before the next.
        let windows: Vec<Window> = self.registry().open_windows().collect();
        let windows = self.window_infos(&windows)?;
        let agent = self.agent();
        let (channels, instances) = (agent.inspect_channels(), agent.inspect_instances());
        drop(agent);
        let modules = self.modules.modules().iter().map(|loaded| {
            let me = &loaded.module.id;
            let instance = self.module_instances(|other| other.module.id == *me).pop();
            let ModuleInfo {
                id,
                version,
                title,
                permissions,
            } = module_info(loaded);
            InspectedModule {
                id,
                version,
                title,
                permissions,
                shown: instance.as_ref().is_some_and(|i| self.module_shows(i)),
                instance_id: instance.map(|instance| instance.to_string()),
            }
        });
        Ok(DeskSnapshot {
            windows,
            modules: modules.collect(),
            left_out: lock(&self.left_out).clone(),
            channels,
            instances,
            activity: activity.entries(),
        })
    }

    /// What the activity is to tell of `input`, which `agent` is about to take: a connection, a
    /// message, the end of a connection, or a user channel set for an instance.
    pub(super) fn noted_input(&self, agent: &Agent, input: &Input<'_>) -> Option<Noted> {
        self.activity.as_ref()?;
        let (instance, what, detail) = match input {
            Input::Connected { instance, app } => {
                (instance, "connected".to_owned(), app.to_string())
            }
            Input::Message { from, json } => {
                let (what, detail) = summary(json)?;
                (*from, what, detail)
            }
            Input::Disconnected { instance } if agent.is_connected(instance) => {
                (*instance, "disconnected".to_owned(), String::new())
            }
            Input::SetUserChannel { instance, channel } => {
                let channel = channel.unwrap_or("none").to_owned();
                (*instance, "userChannelSet".to_owned(), channel)
            }
            Input::Disconnected { .. }
            | Input::CloseFailed(_)
            | Input::Release { .. }
            | Input::Tick => {
                return None;
            }
        };
        Some((instance.clone(), what, detail))
    }

    /// Notes an input to the agent, with why it refused it if it did.
    pub(super) fn record_input(&self, noted: Option<Noted>, refused: Option<&Rejection>) {
        let Some((instance, what, detail)) = noted else {
            return;
        };
        let detail = match refused {
            Some(rejection) => format!("{detail} refused: {rejection}")
                .trim_start()
                .to_owned(),
            None => detail,
        };
        self.record(Some(&instance), &what, &detail);
    }

    /// Publishes `event` to the pages of `audience`, and notes it.
    pub(super) fn announce(&self, event: &Event, audience: &[InstanceId]) {
        if self.activity.is_some() {
            self.record(None, &event.kind(), &named(audience));
        }
        self.ports.events.publish(event, audience);
    }

    /// Notes that `what` happened, from or to `instance`, about `detail`, on a desk started
    /// with `--dev`.
    pub(super) fn record(&self, instance: Option<&InstanceId>, what: &str, detail: &str) {
        if let Some(activity) = &self.activity {
            activity.record(self.ports.clock.now().as_millis(), instance, what, detail);
        }
    }

    /// Forgets what happened, as a new session keeps nothing of the one before.
    pub(super) fn forget_activity(&self) {
        if let Some(activity) = &self.activity {
            activity.clear();
        }
    }
}

/// Who an event went to: the first few instances, and how many more.
fn named(audience: &[InstanceId]) -> String {
    let named: Vec<&str> = audience
        .iter()
        .take(NAMED)
        .map(InstanceId::as_str)
        .collect();
    match (named.is_empty(), audience.len().saturating_sub(NAMED)) {
        (true, _) => "to nobody".to_owned(),
        (false, 0) => format!("to {}", named.join(", ")),
        (false, more) => format!("to {} and {more} more", named.join(", ")),
    }
}
