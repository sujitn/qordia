//! Answers the agent owes until a later input settles them: an `open` waits for the instance
//! it launched to connect and, with a context, to listen for it; a raised intent waits for its
//! handler to listen for it.

use core::time::Duration;
use std::mem;
use std::sync::Arc;

use qordia_core::{AppId, InstanceId, Limit, Timestamp};
use qordia_types::fdc3::{
    AgentEvent, AgentResponse, AppIdentifier, AppRequestMeta, BroadcastEventPayload, OpenError,
    OpenErrorResponsePayload, OpenSuccessResponsePayload, ResolveError,
};

use crate::agent::Agent;
use crate::delivery::Delivery;
use crate::directory;
use crate::raise::Raised;
use crate::turn::Turn;

/// How long an instance has to connect, and to listen for what it was opened or raised with.
/// Shorter than the proxy's wait for a launch, so the app sees the agent's error.
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);

/// The instance owed an answer, and the request it answers.
#[derive(Debug)]
pub(crate) struct Asker {
    pub(crate) from: InstanceId,
    pub(crate) request: AppRequestMeta,
    /// Whether its page has gone, closed or reloaded, so that nothing answers it.
    pub(crate) gone: bool,
}

/// What waits on an instance.
#[derive(Debug)]
pub(crate) enum Awaits {
    /// An `open`, with the context it opened the app with.
    Open(Option<Delivery>),
    /// A raised intent, for the instance to handle.
    Intent(Raised),
}

/// An answer waiting on an instance.
#[derive(Debug)]
pub(crate) struct Waiting {
    started: Timestamp,
    asker: Asker,
    /// The instance, and its app.
    instance: InstanceId,
    app: AppId,
    awaits: Awaits,
}

impl Agent {
    /// The answers that wait for an app to join or to listen, which [`Limit::PendingDeliveries`]
    /// caps.
    #[must_use]
    pub fn deliveries_waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Whether another answer can wait, on a new instance when `launching`.
    pub(crate) fn room_to_wait(&self, launching: bool) -> bool {
        let pending = Limit::PendingDeliveries
            .check(self.waiting.len() + 1)
            .is_ok();
        let room = || Limit::Windows.check(self.instances_held() + 1).is_ok();
        pending && (!launching || room())
    }

    /// Has `asker` wait on `instance`, of `app`, for `awaits`.
    pub(crate) fn wait(
        &mut self,
        turn: &Turn<'_>,
        asker: Asker,
        instance: InstanceId,
        app: AppId,
        awaits: Awaits,
    ) {
        self.waiting.push(Waiting {
            started: turn.now(),
            asker,
            instance,
            app,
            awaits,
        });
    }

    /// Answers what is ready and fails what is overdue. Runs after every input, once the
    /// input's own response has gone.
    pub(crate) fn settle(&mut self, turn: &mut Turn<'_>) {
        for waiting in mem::take(&mut self.waiting) {
            if let Some(ready) = self.ready(&waiting) {
                self.deliver(turn, waiting, ready);
            } else if turn.now().saturating_since(waiting.started) >= DELIVERY_TIMEOUT {
                self.fail(turn, waiting, true);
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
            self.fail(turn, waiting, false);
        }
    }

    /// Marks what `instance` asked for as unanswered, now that its page is gone, so a page
    /// that reloads is never answered for the one before it. What it asked for still happens.
    pub(crate) fn forget_asks(&mut self, instance: &InstanceId) {
        let asked = self.waiting.iter_mut();
        for waiting in asked.filter(|waiting| waiting.asker.from == *instance) {
            waiting.asker.gone = true;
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

    /// The instances [`Limit::Windows`] counts: those connected, and those launched that have
    /// not connected yet.
    pub(crate) fn instances_held(&self) -> usize {
        let waiting = self.waiting.iter();
        let starting = waiting.filter(|waiting| !self.connections.contains_key(&waiting.instance));
        self.connections.len() + starting.count()
    }

    /// The instance waited on, once it is ready.
    fn ready(&self, waiting: &Waiting) -> Option<AppIdentifier> {
        let connection = self.connections.get(&waiting.instance)?;
        let ready = match &waiting.awaits {
            Awaits::Open(delivery) => {
                let delivery = delivery.as_ref();
                delivery.is_none_or(|d| connection.listens_anywhere(&d.context_type))
            }
            Awaits::Intent(raised) => raised.heard_by(connection),
        };
        ready.then(|| directory::identifier(&connection.metadata))
    }

    fn deliver(&mut self, turn: &mut Turn<'_>, waiting: Waiting, ready: AppIdentifier) {
        let asker = waiting.asker;
        let delivery = match waiting.awaits {
            Awaits::Intent(raised) => {
                return self.hand_over(turn, &asker, &waiting.instance, raised);
            }
            Awaits::Open(delivery) => delivery,
        };
        if !asker.gone {
            self.answer_open(turn, &asker.from, &asker.request, Ok(ready));
        }
        let Some(delivery) = delivery else {
            return;
        };
        let payload = BroadcastEventPayload {
            channel_id: None,
            context: delivery.context,
            metadata: delivery.metadata,
        };
        let event = AgentEvent::BroadcastEvent {
            meta: turn.event_meta(),
            payload,
        };
        turn.send_event(&waiting.instance, &Arc::new(event));
    }

    /// Fails what waited: it `timed_out`, or its instance closed or could not start.
    fn fail(&self, turn: &mut Turn<'_>, waiting: Waiting, timed_out: bool) {
        let asker = &waiting.asker;
        if asker.gone {
            return;
        }
        match waiting.awaits {
            Awaits::Open(_) => {
                let connected = self.connections.contains_key(&waiting.instance);
                let error = match (timed_out, connected) {
                    (false, _) => OpenError::ErrorOnLaunch,
                    (true, false) => OpenError::ApiTimeout,
                    (true, true) => OpenError::AppTimeout,
                };
                self.answer_open(turn, &asker.from, &asker.request, Err(error));
            }
            Awaits::Intent(raised) => {
                let failed = Err(ResolveError::IntentDeliveryFailed);
                self.answer_raise(turn, asker, raised.kind, failed);
            }
        }
    }

    /// Sends `from` the answer to its `open`.
    pub(crate) fn answer_open(
        &self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: &AppRequestMeta,
        result: Result<AppIdentifier, OpenError>,
    ) {
        let payload = match result {
            Ok(app_identifier) => OpenSuccessResponsePayload { app_identifier }.into(),
            Err(error) => OpenErrorResponsePayload {
                error: error.into(),
            }
            .into(),
        };
        let response = |meta| AgentResponse::OpenResponse { meta, payload };
        self.answer_later(turn, from, request, response);
    }
}
