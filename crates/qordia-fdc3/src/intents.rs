//! Intents: the listeners apps add for them, and finding the apps that handle them.

use std::collections::BTreeSet;
use std::ops::ControlFlow::{self, Break, Continue};

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{
    AddIntentListenerErrorResponsePayload, AddIntentListenerResponsePayload,
    AddIntentListenerSuccessResponsePayload, AgentResponse, AppIntent, AppRequest, Context,
    FindIntentErrorResponsePayload, FindIntentRequestPayload, FindIntentResponsePayload,
    FindIntentSuccessResponsePayload, FindIntentsByContextErrorResponsePayload,
    FindIntentsByContextRequestPayload, FindIntentsByContextResponsePayload,
    FindIntentsByContextSuccessResponsePayload, IntentMetadata, ResolveError,
};

use crate::agent::Agent;
use crate::channel;
use crate::connection::{Connection, Listener};
use crate::directory::Wanted;
use crate::wire::{Turn, empty};

impl Agent {
    /// Answers an intent request, or gives the request back.
    pub(crate) fn intent_request(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<AgentResponse, AppRequest> {
        Break(match request {
            AppRequest::AddIntentListenerRequest { meta, payload } => {
                AgentResponse::AddIntentListenerResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.add_intent_listener(turn, from, payload.intent),
                }
            }
            AppRequest::IntentListenerUnsubscribeRequest { meta, payload } => {
                let is_intent = |l: &Listener| matches!(l, Listener::Intent { .. });
                self.unsubscribe(from, &payload.listener_uuid, is_intent);
                AgentResponse::IntentListenerUnsubscribeResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: empty(),
                }
            }
            AppRequest::FindIntentRequest { meta, payload } => AgentResponse::FindIntentResponse {
                meta: self.reply(turn, from, &meta),
                payload: self.find_intent(payload),
            },
            AppRequest::FindIntentsByContextRequest { meta, payload } => {
                AgentResponse::FindIntentsByContextResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.find_intents_by_context(payload),
                }
            }
            other => return Continue(other),
        })
    }

    fn add_intent_listener(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
        intent: String,
    ) -> AddIntentListenerResponsePayload {
        let named = !intent.is_empty() && intent.len() <= Limit::IdLength.max();
        let added = if named {
            // FDC3 has no error for a listener over the cap; this is the nearest.
            let listener = Listener::Intent { intent };
            let added = self.add_listener(turn, from, listener);
            added.map_err(|_| ResolveError::IntentDeliveryFailed)
        } else {
            Err(ResolveError::InvalidArguments)
        };
        match added {
            Ok(listener_uuid) => AddIntentListenerSuccessResponsePayload { listener_uuid }.into(),
            Err(error) => AddIntentListenerErrorResponsePayload { error }.into(),
        }
    }

    /// `findIntent`: the apps that handle one intent.
    fn find_intent(&self, payload: FindIntentRequestPayload) -> FindIntentResponsePayload {
        let found = payload.context.map(context_type).transpose();
        let found = found.and_then(|context_type| {
            let wanted = Wanted {
                intent: &payload.intent,
                context_type: context_type.as_deref(),
                result_type: payload.result_type.as_deref(),
            };
            self.app_intent(wanted).ok_or(ResolveError::NoAppsFound)
        });
        match found {
            Ok(app_intent) => FindIntentSuccessResponsePayload { app_intent }.into(),
            Err(error) => FindIntentErrorResponsePayload {
                error: error.into(),
            }
            .into(),
        }
    }

    /// `findIntentsByContext`: each intent the manifest's apps declare for a context, in the
    /// manifest's order, with the apps that handle it.
    fn find_intents_by_context(
        &self,
        payload: FindIntentsByContextRequestPayload,
    ) -> FindIntentsByContextResponsePayload {
        let found = context_type(payload.context).and_then(|context_type| {
            let result_type = payload.result_type.as_deref();
            let intents = self.declared_for(&context_type, result_type);
            let app_intents = self.app_intents(&intents, &context_type, result_type);
            let found = !app_intents.is_empty();
            found
                .then_some(app_intents)
                .ok_or(ResolveError::NoAppsFound)
        });
        match found {
            Ok(app_intents) => FindIntentsByContextSuccessResponsePayload { app_intents }.into(),
            Err(error) => FindIntentsByContextErrorResponsePayload {
                error: error.into(),
            }
            .into(),
        }
    }

    /// The apps that handle each of `intents` for `context_type` and `result_type`, for each
    /// intent any app handles, in order.
    pub(crate) fn app_intents(
        &self,
        intents: &[&str],
        context_type: &str,
        result_type: Option<&str>,
    ) -> Vec<AppIntent> {
        let wanted = |intent| Wanted::for_context(intent, context_type, result_type);
        let found = intents
            .iter()
            .filter_map(|intent| self.app_intent(wanted(intent)));
        found.collect()
    }

    /// The intents the manifest's apps declare for `context_type` with `result_type` (any
    /// result when `None`), once each, in manifest order.
    pub(crate) fn declared_for(&self, context_type: &str, result_type: Option<&str>) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        let apps = self.directory.apps().iter();
        let declared = apps.flat_map(|app| app.intents.keys().map(move |intent| (app, intent)));
        let mut intents = Vec::new();
        for (listing, intent) in declared {
            let wanted = Wanted::for_context(intent, context_type, result_type);
            if listing.handler(wanted).is_some() && seen.insert(intent) {
                intents.push(intent.as_str());
            }
        }
        intents
    }

    /// The apps that handle `wanted`: those of the manifest that declare it, in its order,
    /// then the connected instances that take it now. `None` when there are none.
    pub(crate) fn app_intent(&self, wanted: Wanted<'_>) -> Option<AppIntent> {
        let mut apps = Vec::new();
        let mut display_name = None;
        for listing in self.directory.apps() {
            if let Some(handler) = listing.handler(wanted) {
                display_name = display_name.or_else(|| handler.display_name.clone());
                apps.push(listing.metadata.clone());
            }
        }
        let running = self.connections.values().filter(|c| self.takes(c, wanted));
        apps.extend(running.map(|c| c.metadata.clone()));
        let intent = IntentMetadata {
            name: wanted.intent.to_owned(),
            display_name,
        };
        (!apps.is_empty()).then_some(AppIntent { apps, intent })
    }

    /// Whether `connection` takes `wanted` now: it listens for the intent, and its app takes
    /// what is wanted (see [`crate::directory::Listing::takes`]).
    pub(crate) fn takes(&self, connection: &Connection, wanted: Wanted<'_>) -> bool {
        connection.listens_for_intent(wanted.intent)
            && (self.directory.find(&connection.metadata.app_id))
                .is_some_and(|listing| listing.takes(wanted))
    }
}

/// The type of a context an app sent.
fn context_type(context: Context) -> Result<String, ResolveError> {
    let checked = channel::check(context).map_err(|_| ResolveError::MalformedContext)?;
    Ok(checked.context_type)
}
