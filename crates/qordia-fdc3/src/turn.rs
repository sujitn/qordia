//! One call of the agent, and the messages it sends.

use core::cell::OnceCell;
use std::sync::Arc;

use qordia_core::{AppId, Id, IdGen, IdKind, InstanceId, Timestamp};
use qordia_types::fdc3::{
    self, AgentEvent, AgentEventMeta, AgentResponse, AgentResponseMeta, AppIdentifier,
    AppRequestMeta,
};

use crate::codec::AgentMessage;
use crate::holding::Held;
use crate::outbox::{Close, Launch, Outbox};

/// Marker for the UUIDs the agent creates.
enum Uuid {}
impl IdKind for Uuid {
    const NAME: &'static str = "uuid";
}

/// One call of the agent: when it happens, where new ids come from, and what it sends.
pub(crate) struct Turn<'a> {
    now: Timestamp,
    ids: &'a dyn IdGen,
    outbox: Outbox,
    /// Messages that must follow the response to the request being answered.
    after_response: Vec<(InstanceId, AgentMessage)>,
    /// The FDC3 `traceId` of the first context stamped.
    traced: OnceCell<String>,
}

impl<'a> Turn<'a> {
    pub(crate) fn new(now: Timestamp, ids: &'a dyn IdGen) -> Self {
        Self {
            now,
            ids,
            outbox: Outbox::default(),
            after_response: Vec::new(),
            traced: OnceCell::new(),
        }
    }

    pub(crate) const fn now(&self) -> Timestamp {
        self.now
    }

    /// Has the runtime start an instance of `app`, and returns the id the agent picked for it.
    pub(crate) fn launch(&mut self, app: AppId) -> InstanceId {
        let instance = InstanceId::generate(self.ids);
        let launch = Launch {
            instance: instance.clone(),
            app,
        };
        self.outbox.launch(launch);
        instance
    }

    /// Has the runtime close the window of `instance`, and hand `request` back when it cannot.
    pub(crate) fn close(&mut self, instance: InstanceId, request: AppRequestMeta) {
        self.outbox.close(Close { instance, request });
    }

    /// Has the runtime show `held` to the interceptors.
    pub(crate) fn hold(&mut self, held: Held) {
        self.outbox.hold(held);
    }

    /// Tells the runtime that `instance` is now on another user channel, or on none.
    pub(crate) fn channel_changed(&mut self, instance: &InstanceId) {
        self.outbox.channel_changed(instance);
    }

    /// A fresh UUID for a response, event or listener.
    pub(crate) fn uuid(&self) -> String {
        Id::<Uuid>::generate(self.ids).as_str().to_owned()
    }

    /// The metadata of the response to `request` from `source`.
    pub(crate) fn reply_meta(
        &self,
        request: &AppRequestMeta,
        source: Option<AppIdentifier>,
    ) -> AgentResponseMeta {
        AgentResponseMeta {
            request_uuid: fdc3::ResponseUuid(request.request_uuid.0.clone()),
            response_uuid: fdc3::ResponseUuid(self.uuid()),
            source,
            timestamp: fdc3::Timestamp(self.now.to_iso8601()),
        }
    }

    pub(crate) fn event_meta(&self) -> AgentEventMeta {
        AgentEventMeta {
            event_uuid: fdc3::EventUuid(self.uuid()),
            timestamp: fdc3::Timestamp(self.now.to_iso8601()),
        }
    }

    /// Sends `response`, then whatever had to follow it.
    pub(crate) fn send_response(&mut self, to: &InstanceId, response: AgentResponse) {
        self.outbox
            .push(to.clone(), AgentMessage::Response(Box::new(response)));
        for (to, message) in self.after_response.drain(..) {
            self.outbox.push(to, message);
        }
    }

    /// Sends `event` once the response to the current request has gone, such as an event for
    /// a listener that the proxy adds only when that response arrives.
    pub(crate) fn send_after_response(&mut self, to: &InstanceId, event: AgentEvent) {
        let event = AgentMessage::Event(Arc::new(event));
        self.after_response.push((to.clone(), event));
    }

    pub(crate) fn send_event(&mut self, to: &InstanceId, event: &Arc<AgentEvent>) {
        self.outbox
            .push(to.clone(), AgentMessage::Event(Arc::clone(event)));
    }

    /// Notes that a context was stamped with the FDC3 `trace_id`. The first is the trace of
    /// what the input sent.
    pub(crate) fn stamped(&self, trace_id: &str) {
        let _first = self.traced.get_or_init(|| trace_id.to_owned());
    }

    pub(crate) fn into_outbox(self) -> Outbox {
        debug_assert!(
            self.after_response.is_empty(),
            "messages queued for after a response that was never sent"
        );
        let mut outbox = self.outbox;
        outbox.trace = self.traced.into_inner();
        outbox
    }
}
