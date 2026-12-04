//! Raising intents: `raiseIntent` and `raiseIntentForContext`, handing an intent to its
//! handler, and answering the instance that raised it.

use std::ops::ControlFlow::{self, Break, Continue};
use std::sync::Arc;

use qordia_core::InstanceId;
use qordia_types::fdc3::{
    AgentEvent, AgentResponse, AppIdentifier, AppIntent, AppProvidableContextMetadata, AppRequest,
    AppRequestMeta, Context, IntentEventPayload, IntentResolution, RaiseIntentErrorResponsePayload,
    RaiseIntentForContextNeedsResolutionResponsePayload, RaiseIntentForContextResponsePayload,
    RaiseIntentNeedsResolutionResponsePayload, RaiseIntentResponsePayload,
    RaiseIntentSuccessResponsePayload, ResolveError,
};

use crate::agent::Agent;
use crate::connection::Connection;
use crate::delivery::Delivery;
use crate::resolve::Resolution;
use crate::turn::Turn;
use crate::waiting::{Asker, Awaits};

/// Which call raised an intent, which decides how it is answered.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RaiseKind {
    Intent,
    ForContext,
}

/// An intent on its way to its handler.
#[derive(Debug)]
pub(crate) struct Raised {
    pub(crate) intent: String,
    pub(crate) delivery: Delivery,
    pub(crate) kind: RaiseKind,
}

impl Raised {
    /// Whether `connection` listens for it.
    pub(crate) fn heard_by(&self, connection: &Connection) -> bool {
        connection.listens_for_intent(&self.intent, Some(&self.delivery.context_type))
    }
}

/// What a raise is answered with: where the intent went, or the options to choose from.
pub(crate) enum Answer {
    Resolved(IntentResolution),
    Choose(Vec<AppIntent>),
}

/// A raise as the app asked for it.
struct Asked {
    request: AppRequestMeta,
    kind: RaiseKind,
    /// The intent, or `None` for any the manifest declares for the context.
    intent: Option<String>,
    context: Context,
    metadata: Option<AppProvidableContextMetadata>,
    target: Option<AppIdentifier>,
    new_instance: Option<bool>,
}

impl Agent {
    /// Answers a request about raising intents, or gives the request back. Answers to raises
    /// and results go out in the same turn or later, so the response is always `None`.
    pub(crate) fn raise_request(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<Option<AgentResponse>, AppRequest> {
        let asked = match request {
            AppRequest::RaiseIntentRequest { meta, payload } => Asked {
                request: meta,
                kind: RaiseKind::Intent,
                intent: Some(payload.intent),
                context: payload.context,
                metadata: payload.metadata,
                target: payload.app,
                new_instance: payload.new_instance,
            },
            AppRequest::RaiseIntentForContextRequest { meta, payload } => Asked {
                request: meta,
                kind: RaiseKind::ForContext,
                intent: None,
                context: payload.context,
                metadata: payload.metadata,
                target: payload.app,
                new_instance: payload.new_instance,
            },
            AppRequest::IntentResultRequest { meta, payload } => {
                self.take_result(turn, from, &meta, payload);
                return Break(None);
            }
            other => return Continue(other),
        };
        self.raise(turn, from, asked);
        Break(None)
    }

    fn raise(&mut self, turn: &mut Turn<'_>, from: &InstanceId, call: Asked) {
        let delivery = self.delivery(turn, from, call.context, call.metadata);
        let delivery = delivery.map_err(|_| ResolveError::MalformedContext);
        let resolved = delivery.and_then(|delivery| {
            let context_type = delivery.context_type.as_str();
            let intents = match &call.intent {
                Some(intent) => vec![intent.as_str()],
                None => self.declared_for(context_type, None),
            };
            let target = call.target.as_ref();
            let resolution = self.resolve(&intents, context_type, target, call.new_instance)?;
            Ok((resolution, delivery))
        });
        let kind = call.kind;
        let asker = Asker {
            from: from.clone(),
            request: call.request,
            gone: false,
        };
        match resolved {
            Ok((resolution, delivery)) => self.act(turn, asker, kind, resolution, delivery),
            Err(error) => self.answer_raise(turn, &asker, kind, Err(error)),
        }
    }

    /// Delivers, waits, launches or offers the choice, as `resolution` says.
    fn act(
        &mut self,
        turn: &mut Turn<'_>,
        asker: Asker,
        kind: RaiseKind,
        resolution: Resolution,
        delivery: Delivery,
    ) {
        let (instance, app, intent) = match resolution {
            Resolution::Choose(options) => {
                return self.answer_raise(turn, &asker, kind, Ok(Answer::Choose(options)));
            }
            Resolution::Use {
                instance,
                app,
                intent,
            } => (Some(instance), app, intent),
            Resolution::Launch { app, intent } => (None, app, intent),
        };
        let raised = Raised {
            intent,
            delivery,
            kind,
        };
        let listens = |instance: &InstanceId| {
            let connection = self.connections.get(instance);
            connection.is_some_and(|connection| raised.heard_by(connection))
        };
        if let Some(handler) = instance.as_ref().filter(|i| listens(i)) {
            return self.hand_over(turn, &asker, handler, raised);
        }
        if !self.room_to_wait(instance.is_none()) || !self.room_for_result() {
            let failed = Err(ResolveError::IntentDeliveryFailed);
            return self.answer_raise(turn, &asker, kind, failed);
        }
        let instance = instance.unwrap_or_else(|| turn.launch(app.clone()));
        self.wait(turn, asker, instance, app, Awaits::Intent(raised));
    }

    /// Hands `raised` to `handler`, then tells the raiser where it went. The handler owes the
    /// raiser a result from then on, unless the raiser's page has gone.
    pub(crate) fn hand_over(
        &mut self,
        turn: &mut Turn<'_>,
        asker: &Asker,
        handler: &InstanceId,
        raised: Raised,
    ) {
        let room = self.room_for_result();
        let Some(source) = self.identify(handler).filter(|_| room) else {
            let failed = Err(ResolveError::IntentDeliveryFailed);
            return self.answer_raise(turn, asker, raised.kind, failed);
        };
        let meta = turn.event_meta();
        let event_uuid = meta.event_uuid.0.clone();
        let payload = IntentEventPayload {
            context: raised.delivery.context,
            intent: raised.intent.clone(),
            metadata: raised.delivery.metadata,
            raise_intent_request_uuid: asker.request.request_uuid.0.clone(),
        };
        turn.send_event(
            handler,
            &Arc::new(AgentEvent::IntentEvent { meta, payload }),
        );
        self.owe(turn, event_uuid, asker, handler);
        let intent_resolution = IntentResolution {
            intent: raised.intent,
            source,
        };
        let answer = Ok(Answer::Resolved(intent_resolution));
        self.answer_raise(turn, asker, raised.kind, answer);
    }

    /// Answers a raise, unless the page that raised it has gone.
    pub(crate) fn answer_raise(
        &self,
        turn: &mut Turn<'_>,
        asker: &Asker,
        kind: RaiseKind,
        answer: Result<Answer, ResolveError>,
    ) {
        if asker.gone {
            return;
        }
        let response = |meta| match kind {
            RaiseKind::Intent => AgentResponse::RaiseIntentResponse {
                meta,
                payload: intent_payload(answer),
            },
            RaiseKind::ForContext => AgentResponse::RaiseIntentForContextResponse {
                meta,
                payload: for_context_payload(answer),
            },
        };
        self.answer_later(turn, &asker.from, &asker.request, response);
    }
}

fn intent_payload(answer: Result<Answer, ResolveError>) -> RaiseIntentResponsePayload {
    let error = match answer {
        Ok(Answer::Resolved(intent_resolution)) => {
            return RaiseIntentSuccessResponsePayload { intent_resolution }.into();
        }
        // One intent gives one set of options.
        Ok(Answer::Choose(options)) => match options.into_iter().next() {
            Some(app_intent) => {
                return RaiseIntentNeedsResolutionResponsePayload { app_intent }.into();
            }
            None => ResolveError::NoAppsFound,
        },
        Err(error) => error,
    };
    RaiseIntentErrorResponsePayload {
        error: error.into(),
    }
    .into()
}

fn for_context_payload(
    answer: Result<Answer, ResolveError>,
) -> RaiseIntentForContextResponsePayload {
    match answer {
        Ok(Answer::Resolved(intent_resolution)) => {
            RaiseIntentSuccessResponsePayload { intent_resolution }.into()
        }
        Ok(Answer::Choose(app_intents)) => {
            RaiseIntentForContextNeedsResolutionResponsePayload { app_intents }.into()
        }
        Err(error) => RaiseIntentErrorResponsePayload {
            error: error.into(),
        }
        .into(),
    }
}
