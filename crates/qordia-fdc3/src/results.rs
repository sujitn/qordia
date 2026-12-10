//! Intent results: a handler that took an intent owes the instance that raised it a result,
//! which the agent passes on.

use core::time::Duration;

use qordia_core::{InstanceId, Limit, Timestamp};
use qordia_types::fdc3::{
    AgentResponse, AppRequestMeta, ChannelType, IntentResult, IntentResultRequestPayload,
    RaiseIntentResultErrorResponsePayload, RaiseIntentResultResponsePayload,
    RaiseIntentResultSuccessResponsePayload, ResultError,
};

use crate::agent::Agent;
use crate::codec::{self, empty};
use crate::turn::Turn;
use crate::waiting::Asker;

/// How long a handler has to return its result. FDC3 sets no limit, and conformance needs
/// more than a minute.
const RESULT_TIMEOUT: Duration = Duration::from_secs(600);

/// A result a handler owes the instance that raised an intent.
#[derive(Debug)]
pub(crate) struct Owed {
    started: Timestamp,
    raiser: InstanceId,
    /// The raise, whose answer the result is.
    request: AppRequestMeta,
    handler: InstanceId,
}

impl Agent {
    /// Records that `handler`, sent the intent event `event_uuid`, owes `asker` a result.
    pub(crate) fn owe(
        &mut self,
        turn: &Turn<'_>,
        event_uuid: String,
        asker: &Asker,
        handler: &InstanceId,
    ) {
        if asker.gone {
            return;
        }
        let owed = Owed {
            started: turn.now(),
            raiser: asker.from.clone(),
            request: asker.request.clone(),
            handler: handler.clone(),
        };
        self.results.insert(event_uuid, owed);
    }

    /// `intentResult`: passes the result on when `from` owes it, then acknowledges it. A
    /// private channel in the result admits the raiser when the handler is a member.
    pub(crate) fn take_result(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: &AppRequestMeta,
        payload: IntentResultRequestPayload,
    ) {
        let key = &payload.intent_event_uuid;
        let due = self
            .results
            .get(key)
            .is_some_and(|owed| owed.handler == *from);
        let owed = if due { self.results.remove(key) } else { None };
        if let Some(owed) = owed {
            if let IntentResult::Channel { channel } = &payload.intent_result
                && channel.type_ == ChannelType::Private
                && self.channels.usable(&channel.id, from).is_ok()
            {
                self.channels.admit(&channel.id, owed.raiser.clone());
            }
            let handler = self.identify(from);
            let said = payload.metadata;
            let result = RaiseIntentResultSuccessResponsePayload {
                intent_result: payload.intent_result,
                result_metadata: handler.map(|from| codec::context_metadata(turn, from, said)),
            };
            self.pay(turn, &owed, result.into());
        }
        let meta = self.reply(turn, from, request);
        let response = AgentResponse::IntentResultResponse {
            meta,
            payload: empty(),
        };
        turn.send_response(from, response);
    }

    /// The intent results owed to apps that raised intents, which [`Limit::PendingResults`] caps.
    #[must_use]
    pub fn results_owed(&self) -> usize {
        self.results.len()
    }

    /// Whether another result can be owed.
    pub(crate) fn room_for_result(&self) -> bool {
        Limit::PendingResults.check(self.results.len() + 1).is_ok()
    }

    /// Fails what `instance` owes, now that its page is gone, and drops what is owed to it.
    pub(crate) fn forget_results(&mut self, turn: &mut Turn<'_>, instance: &InstanceId) {
        self.fail_results(turn, |owed| {
            owed.handler == *instance || owed.raiser == *instance
        });
    }

    /// Fails the results owed for too long. Runs after every input.
    pub(crate) fn settle_results(&mut self, turn: &mut Turn<'_>) {
        let now = turn.now();
        self.fail_results(turn, |owed| {
            now.saturating_since(owed.started) >= RESULT_TIMEOUT
        });
    }

    /// Fails the results `picked` picks with `NoResultReturned`.
    fn fail_results(&mut self, turn: &mut Turn<'_>, picked: impl Fn(&Owed) -> bool) {
        let failed = self.results.extract_if(.., |_, owed| picked(owed));
        let failed: Vec<Owed> = failed.map(|(_, owed)| owed).collect();
        for owed in failed {
            let error = ResultError::NoResultReturned.into();
            let failure = RaiseIntentResultErrorResponsePayload { error };
            self.pay(turn, &owed, failure.into());
        }
    }

    /// Sends the raiser its result.
    fn pay(&self, turn: &mut Turn<'_>, owed: &Owed, payload: RaiseIntentResultResponsePayload) {
        let response = |meta| AgentResponse::RaiseIntentResultResponse { meta, payload };
        self.answer_later(turn, &owed.raiser, &owed.request, response);
    }
}
