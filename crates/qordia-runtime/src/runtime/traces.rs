//! Traces of what apps ask of the desk, when policy wants them (`TelemetryMode` `full`): a span of
//! each FDC3 message an app sends, of each context an app gets, of each platform call, and of each
//! app's launch. A context's spans are in the trace of its FDC3 `traceId`, and each app's span of
//! it follows from the span of the message that sent it, so a broadcast and its delivery to
//! another app are one trace, whenever the delivery comes.

use std::sync::Arc;

use qordia_audit::{Attribute, Span, SpanId, SpanKind, TraceId};
use qordia_core::{InstanceId, Timestamp, lock};
use qordia_fdc3::{Delivered, Input, Outbox, request_type};
use qordia_permissions::Command;

use super::calls::Caller;
use super::{Reply, Runtime};

/// An FDC3 message from an app that has a span: who sent it, and the message.
pub(super) type Traced<'a> = (&'a InstanceId, &'a str);

impl Runtime {
    /// The FDC3 message of `input`, if it has a span. `None` when the desk keeps no traces.
    pub(super) fn traced<'a>(&self, input: &Input<'a>) -> Option<Traced<'a>> {
        self.ports.telemetry.as_ref()?;
        match *input {
            Input::Message { from, json } => Some((from, json)),
            _ => None,
        }
    }

    /// The spans of one input to the agent, which it took at `start` and whose messages went out
    /// with `outbox`: of the message `traced`, and of each context the agent sent on. Once the
    /// agent is free, as the message is read again for its type.
    pub(super) fn trace(&self, traced: Option<Traced<'_>>, start: Timestamp, outbox: &Outbox) {
        let Some(telemetry) = &self.ports.telemetry else {
            return;
        };
        let end = self.ports.clock.now();
        if let Some((from, json)) = traced
            && let (Some(name), Ok(app)) = (request_type(json), self.fdc3_app_of(from))
        {
            // The trace of the context it sent, which stamped it as the desk took the message.
            let (trace, id) = match outbox.trace() {
                Some(trace_id) => (
                    TraceId::of_fdc3(trace_id),
                    SpanId::of_context(trace_id, from.as_str(), &start.to_iso8601()),
                ),
                None => (self.new_trace(), self.new_span()),
            };
            telemetry.span(Span {
                trace,
                id,
                parent: None,
                name,
                kind: SpanKind::Server,
                service: app,
                start,
                end,
                attributes: vec![Attribute::instance(from)],
                error: None,
            });
        }
        for delivered in outbox.delivered() {
            let Ok(app) = self.fdc3_app_of(delivered.to) else {
                continue;
            };
            let metadata = delivered.metadata;
            let sender = metadata.source.instance_id.as_deref();
            let parent = sender
                .map(|sender| SpanId::of_context(&metadata.trace_id, sender, &metadata.timestamp));
            telemetry.span(Span {
                trace: TraceId::of_fdc3(&metadata.trace_id),
                id: self.new_span(),
                parent,
                name: delivered.event.to_owned(),
                kind: SpanKind::Consumer,
                service: app,
                start,
                end,
                attributes: attributes(delivered),
                error: None,
            });
        }
    }

    /// `reply`, which also ends the span of the call `command` that `caller` made, if the desk
    /// keeps traces. FDC3 messages have spans of their own.
    pub(super) fn traced_reply(&self, caller: &Caller, command: Command, reply: Reply) -> Reply {
        let (Some(telemetry), Caller::App(me) | Caller::Module(me)) =
            (&self.ports.telemetry, caller)
        else {
            return reply;
        };
        if command == Command::Fdc3Post {
            return reply;
        }
        let Ok(app) = self.fdc3_app_of(me) else {
            return reply;
        };
        let (telemetry, clock) = (Arc::clone(telemetry), Arc::clone(&self.ports.clock));
        let start = clock.now();
        let span = Span {
            trace: self.new_trace(),
            id: self.new_span(),
            parent: None,
            name: command.name().to_owned(),
            kind: SpanKind::Server,
            service: app,
            start,
            end: start,
            attributes: vec![Attribute::instance(me)],
            error: None,
        };
        Box::new(move |answer| {
            let error = answer.as_ref().err().map(|error| error.code);
            telemetry.span(Span {
                end: clock.now(),
                error,
                ..span
            });
            reply(answer);
        })
    }

    /// The span of the launch of `instance`, from when the desk asked for its window to when its
    /// page first joined the agent, if the desk keeps traces. A page that reloads joins again,
    /// with no span; a window that closes first has none.
    pub(super) fn trace_launch(&self, instance: &InstanceId) {
        let Some(telemetry) = &self.ports.telemetry else {
            return;
        };
        let asked = lock(&self.owned)
            .get_mut(instance)
            .and_then(|it| it.asked.take());
        let Some(start) = asked else {
            return;
        };
        let Ok(app) = self.fdc3_app_of(instance) else {
            return;
        };
        telemetry.span(Span {
            trace: self.new_trace(),
            id: self.new_span(),
            parent: None,
            name: "app.launch".to_owned(),
            kind: SpanKind::Internal,
            service: app,
            start,
            end: self.ports.clock.now(),
            attributes: vec![Attribute::instance(instance)],
            error: None,
        });
    }

    fn new_trace(&self) -> TraceId {
        TraceId::new(self.ports.ids.next_u128())
    }

    fn new_span(&self) -> SpanId {
        SpanId::new(self.ports.ids.next_u128())
    }
}

/// What the span of the app that got the context `delivered` says: its instance, and the
/// channel, intent and type of the context.
fn attributes(delivered: Delivered<'_>) -> Vec<Attribute> {
    let mut attributes = vec![Attribute::instance(delivered.to)];
    attributes.extend(delivered.channel.map(Attribute::channel));
    attributes.extend(delivered.intent.map(Attribute::intent));
    attributes.push(Attribute::context_type(delivered.context_type));
    attributes
}
