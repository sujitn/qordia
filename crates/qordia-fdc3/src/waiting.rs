//! Answers the agent owes until a later input settles them: an `open` waits for the instance
//! it launched to connect and, with a context, to listen for it.

use core::time::Duration;
use std::mem;
use std::sync::Arc;

use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_types::fdc3::{
    AgentEvent, AgentResponse, AppIdentifier, AppRequestMeta, BroadcastEventPayload, OpenError,
    OpenErrorResponsePayload, OpenSuccessResponsePayload,
};

use crate::agent::Agent;
use crate::channel::Checked;
use crate::directory;
use crate::wire::Turn;

/// How long a launched app has to connect, and to listen for the context it was opened with.
/// Shorter than the proxy's wait for a launch, so the app sees the agent's error.
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);

/// An `open` waiting for the instance it launched.
#[derive(Debug)]
pub(crate) struct Waiting {
    /// When the app asked.
    pub(crate) started: Timestamp,
    /// The instance that asked, and its request.
    pub(crate) from: InstanceId,
    pub(crate) request: AppRequestMeta,
    /// The asking instance as the launched one sees it (`originatingApp`).
    pub(crate) origin: AppIdentifier,
    /// The launched instance, and its app.
    pub(crate) instance: InstanceId,
    pub(crate) app: AppId,
    /// What it was opened with.
    pub(crate) context: Option<Checked>,
}

impl Agent {
    /// Answers what is ready and fails what is overdue. Runs after every input, once the
    /// input's own response has gone.
    pub(crate) fn settle(&mut self, turn: &mut Turn<'_>) {
        for waiting in mem::take(&mut self.waiting) {
            if let Some(opened) = self.ready(&waiting) {
                self.deliver(turn, waiting, opened);
            } else if turn.now().saturating_since(waiting.started) >= DELIVERY_TIMEOUT {
                let timeout = Err(OpenError::AppTimeout);
                self.answer_open(turn, &waiting.from, &waiting.request, timeout);
            } else {
                self.waiting.push(waiting);
            }
        }
    }

    /// Fails what waits on `instance`, which closed or could not be launched. A reload is not
    /// a close, so what waits on a reloading instance keeps waiting.
    pub(crate) fn abandon(&mut self, turn: &mut Turn<'_>, instance: &InstanceId) {
        let lost = self
            .waiting
            .extract_if(.., |waiting| waiting.instance == *instance);
        for waiting in lost.collect::<Vec<_>>() {
            let failed = Err(OpenError::ErrorOnLaunch);
            self.answer_open(turn, &waiting.from, &waiting.request, failed);
        }
    }

    /// The app an instance id belongs to: that of the instance connected under it, or of the
    /// one being launched under it.
    pub(crate) fn app_of(&self, instance: &InstanceId) -> Option<&str> {
        if let Some(connection) = self.connections.get(instance) {
            return Some(&connection.metadata.app_id);
        }
        let launch = self
            .waiting
            .iter()
            .find(|waiting| waiting.instance == *instance);
        launch.map(|waiting| waiting.app.as_str())
    }

    /// The instances [`qordia_core::Limit::Windows`] counts: those connected, and those
    /// launched that have not connected yet.
    pub(crate) fn instances_held(&self) -> usize {
        let waiting = self.waiting.iter();
        let starting = waiting.filter(|waiting| !self.connections.contains_key(&waiting.instance));
        self.connections.len() + starting.count()
    }

    /// The launched instance, once it is ready for the answer.
    fn ready(&self, waiting: &Waiting) -> Option<AppIdentifier> {
        let connection = self.connections.get(&waiting.instance)?;
        let context = waiting.context.as_ref();
        let listens = context.is_none_or(|c| connection.listens_anywhere(&c.context_type));
        listens.then(|| directory::identifier(&connection.metadata))
    }

    /// Answers the `open`, then hands the new instance its context.
    fn deliver(&self, turn: &mut Turn<'_>, waiting: Waiting, opened: AppIdentifier) {
        self.answer_open(turn, &waiting.from, &waiting.request, Ok(opened));
        let Some(context) = waiting.context else {
            return;
        };
        let payload = BroadcastEventPayload {
            channel_id: None,
            context: context.context,
            originating_app: Some(waiting.origin),
        };
        let event = AgentEvent::BroadcastEvent {
            meta: turn.event_meta(),
            payload,
        };
        turn.send_event(&waiting.instance, &Arc::new(event));
    }

    /// Sends `from` the answer to its `open`, unless it is gone.
    pub(crate) fn answer_open(
        &self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: &AppRequestMeta,
        result: Result<AppIdentifier, OpenError>,
    ) {
        if !self.connections.contains_key(from) {
            return;
        }
        let payload = match result {
            Ok(app_identifier) => OpenSuccessResponsePayload { app_identifier }.into(),
            Err(error) => OpenErrorResponsePayload {
                error: error.into(),
            }
            .into(),
        };
        let meta = self.reply(turn, from, request);
        turn.send_response(from, AgentResponse::OpenResponse { meta, payload });
    }
}
