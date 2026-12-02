//! `Transport` over Tauri IPC: the page in each app window hands over a `Channel` when it
//! joins the desktop agent, and the agent's messages go down it as JSON.

use core::fmt;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use qordia_core::InstanceId;
#[cfg(doc)]
use qordia_core::Limit;
use qordia_fdc3::{AgentMessage, Transport};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Manager, Runtime};

/// The channel of the page in each app window that has joined the desktop agent. The runtime
/// attaches a channel only for a page the agent takes, which it caps at [`Limit::Windows`],
/// and each goes once its window has left the agent.
#[derive(Default)]
pub struct TauriTransport {
    channels: Mutex<BTreeMap<InstanceId, Channel>>,
}

/// The transport for the desk's pages, kept by `app` for the FDC3 commands. The shell puts
/// the same one in the runtime's ports.
pub fn manage_transport<R: Runtime, M: Manager<R>>(app: &M) -> Arc<TauriTransport> {
    let transport = Arc::new(TauriTransport::default());
    app.manage(Arc::clone(&transport));
    transport
}

impl TauriTransport {
    /// Sends what goes to `instance` down `channel` from now on, in place of the channel of
    /// the page before a reload.
    pub fn connect(&self, instance: InstanceId, channel: Channel) {
        self.channels().insert(instance, channel);
    }

    /// Stops sending to `instance`, whose window has gone.
    pub fn disconnect(&self, instance: &InstanceId) {
        self.channels().remove(instance);
    }

    fn channels(&self) -> MutexGuard<'_, BTreeMap<InstanceId, Channel>> {
        self.channels.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Transport for TauriTransport {
    /// Queues the message for the page's webview and returns: Tauri hands it to the page on
    /// the event loop, so this never waits for it.
    fn send(&self, instance: &InstanceId, message: &AgentMessage) {
        let channel = self.channels().get(instance).cloned();
        let Some(channel) = channel else {
            tracing::debug!(%instance, "no page to send a desktop agent message to");
            return;
        };
        let json = serde_json::to_string(message).map_err(|error| error.to_string());
        let sent = json.and_then(|json| {
            let body = InvokeResponseBody::Json(json);
            channel.send(body).map_err(|error| error.to_string())
        });
        if let Err(error) = sent {
            tracing::warn!(%instance, %error, "cannot send a desktop agent message");
        }
    }
}

impl fmt::Debug for TauriTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let channels = self.channels();
        f.debug_set().entries(channels.keys()).finish()
    }
}
