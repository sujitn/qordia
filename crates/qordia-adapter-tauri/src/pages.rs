//! What the runtime sends to the pages in app and module windows: `Transport` and `EventSink`
//! over the Tauri IPC channels the pages hand over.

use core::fmt;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use qordia_core::{InstanceId, lock};
use qordia_fdc3::{AgentMessage, Transport};
use qordia_runtime::{Event, EventSink};
use qordia_types::windows_v1::WindowEventType;
use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, Runtime};

/// The channels of one page.
#[derive(Default)]
struct Page {
    /// Where the desktop agent's messages go, once the page has joined it.
    agent: Option<Channel>,
    /// Where events go, once the page watches them.
    events: Option<Channel>,
}

/// The page in each app window that has handed over a channel, while it lasts.
#[derive(Default)]
pub struct Pages {
    pages: Mutex<BTreeMap<InstanceId, Page>>,
}

/// The desk's pages, kept by `app` for the commands that bring channels. The shell puts the
/// same ones in the runtime's ports.
pub fn manage_pages<R: Runtime, M: Manager<R>>(app: &M) -> Arc<Pages> {
    let pages = Arc::new(Pages::default());
    app.manage(Arc::clone(&pages));
    pages
}

/// The page in the window of `instance` has gone: the window closed, or is loading another page,
/// which may be another site's. Nothing more is sent to it.
pub(crate) fn gone<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId) {
    if let Some(pages) = app.try_state::<Arc<Pages>>() {
        pages.leave(instance);
    }
}

impl Pages {
    /// Sends the desktop agent's messages for `instance` down `channel` from now on.
    pub(crate) fn join(&self, instance: InstanceId, channel: Channel) {
        self.pages().entry(instance).or_default().agent = Some(channel);
    }

    /// Sends the events `instance` may hear of down `channel` from now on.
    pub(crate) fn watch(&self, instance: InstanceId, channel: Channel) {
        self.pages().entry(instance).or_default().events = Some(channel);
    }

    /// Stops sending to the page of `instance`.
    pub(crate) fn leave(&self, instance: &InstanceId) {
        self.pages().remove(instance);
    }

    /// Queues `message` for the page of `instance`, if it has handed over the channel `pick`
    /// takes, and returns: Tauri hands it to the page on the event loop, so this never waits
    /// for it.
    fn queue(
        &self,
        instance: &InstanceId,
        pick: impl FnOnce(&Page) -> Option<Channel>,
        message: &str,
    ) {
        let Some(channel) = self.pages().get(instance).and_then(pick) else {
            return;
        };
        if let Err(error) = channel.send(InvokeResponseBody::Json(message.to_owned())) {
            tracing::warn!(%instance, %error, "cannot send to a page");
        }
    }

    fn pages(&self) -> MutexGuard<'_, BTreeMap<InstanceId, Page>> {
        lock(&self.pages)
    }
}

impl Transport for Pages {
    fn send(&self, instance: &InstanceId, message: &AgentMessage) {
        if let Some(json) = json(message) {
            self.queue(instance, |page| page.agent.clone(), &json);
        }
    }
}

impl EventSink for Pages {
    fn publish(&self, event: &Event, audience: &[InstanceId]) {
        match event {
            Event::Window(event) => {
                let (type_, window) = (event.type_, &event.window);
                if matches!(
                    type_,
                    WindowEventType::AppLaunched | WindowEventType::AppClosed
                ) {
                    let (app, instance) = (&window.app_id, &window.instance_id);
                    tracing::info!(app, instance, "{type_}");
                }
            }
            Event::Session(event) => tracing::info!(state = %event.state, "{}", event.type_),
            Event::ChoiceRequested(request) => {
                let choices = request.choices.len();
                tracing::info!(id = request.id, choices, "intent choice asked");
            }
            Event::NotificationCreated(created) => {
                let notification = &created.notification;
                tracing::info!(
                    id = notification.id,
                    app = notification.app.app_id,
                    "notification"
                );
            }
            Event::CommandRun(run) => tracing::info!(command = run.command, "command run"),
            Event::MonitorsChanged(_) => tracing::info!("the monitors changed"),
            Event::State(_)
            | Event::Workspace(_)
            | Event::ChoiceCancelled(_)
            | Event::SettingChanged(_)
            | Event::InterceptionRequested(_) => {}
        }
        let Some(json) = json(event) else { return };
        for instance in audience {
            self.queue(instance, |page| page.events.clone(), &json);
        }
    }
}

fn json(message: &impl Serialize) -> Option<String> {
    serde_json::to_string(message)
        .inspect_err(|error| tracing::warn!(%error, "cannot write a message as JSON"))
        .ok()
}

impl fmt::Debug for Pages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.pages().keys()).finish()
    }
}
