//! Intents: the listeners apps add for them, and finding the apps that handle them.

use std::collections::BTreeSet;
use std::ops::ControlFlow::{self, Break, Continue};

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{
    AddIntentListenerErrorResponsePayload, AddIntentListenerRequestPayload,
    AddIntentListenerResponsePayload, AddIntentListenerSuccessResponsePayload, AgentResponse,
    AppIntent, AppMetadata, AppRequest, Context, FindIntentErrorResponsePayload,
    FindIntentRequestPayload, FindIntentResponsePayload, FindIntentSuccessResponsePayload,
    FindIntentsByContextErrorResponsePayload, FindIntentsByContextRequestPayload,
    FindIntentsByContextResponsePayload, FindIntentsByContextSuccessResponsePayload,
    IntentMetadata, ListenerUuid, ResolveError,
};

use crate::agent::Agent;
use crate::codec::empty;
use crate::connection::{Connection, Listener};
use crate::context_types::ContextTypes;
use crate::delivery;
use crate::directory::Wanted;
use crate::turn::Turn;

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
                    payload: self.add_intent_listener(turn, from, payload),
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
                payload: self.find_intent(&payload),
            },
            AppRequest::FindIntentsByContextRequest { meta, payload } => {
                AgentResponse::FindIntentsByContextResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.find_intents_by_context(&payload),
                }
            }
            other => return Continue(other),
        })
    }

    fn add_intent_listener(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
        payload: AddIntentListenerRequestPayload,
    ) -> AddIntentListenerResponsePayload {
        match self.handle_intent(turn, from, payload) {
            Ok(listener_uuid) => AddIntentListenerSuccessResponsePayload { listener_uuid }.into(),
            Err(error) => AddIntentListenerErrorResponsePayload { error }.into(),
        }
    }

    /// Has `from` handle an intent, for some context types or for all. At most one of its
    /// listeners takes each raise, since the raiser gets one result.
    fn handle_intent(
        &mut self,
        turn: &Turn<'_>,
        from: &InstanceId,
        payload: AddIntentListenerRequestPayload,
    ) -> Result<ListenerUuid, ResolveError> {
        let intent = payload.intent;
        if intent.is_empty() || intent.len() > Limit::IdLength.max() {
            return Err(ResolveError::InvalidArguments);
        }
        let types = ContextTypes::new(payload.context_types);
        let types = types.map_err(|_| ResolveError::InvalidArguments)?;
        let conflicts = |held: &ContextTypes| held.overlap(&types);
        let connection = self.connections.get(from);
        if connection.is_some_and(|c| c.context_types_for(&intent).any(conflicts)) {
            return Err(ResolveError::IntentListenerConflict);
        }
        let added = self.add_listener(turn, from, Listener::Intent { intent, types });
        // FDC3 has no error for a listener over the cap; this is the nearest.
        added.map_err(|_| ResolveError::IntentDeliveryFailed)
    }

    /// `findIntent`: the apps that handle one intent.
    fn find_intent(&self, payload: &FindIntentRequestPayload) -> FindIntentResponsePayload {
        let found = payload.context.as_ref().map(context_type).transpose();
        let found = found.and_then(|context_type| {
            let wanted = Wanted {
                intent: &payload.intent,
                context_type,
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
        payload: &FindIntentsByContextRequestPayload,
    ) -> FindIntentsByContextResponsePayload {
        let found = context_type(&payload.context).and_then(|context_type| {
            let result_type = payload.result_type.as_deref();
            let intents = self.declared_for(context_type, result_type);
            let app_intents = self.app_intents(&intents, context_type, result_type);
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

    /// The intents the desk's apps and modules declare for `context_type` with `result_type`
    /// (any result when `None`), once each, in the directory's order.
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
    /// then the connected instances that take it now, modules among them. The intent is named
    /// by the first of them that names it. `None` when there are none.
    pub(crate) fn app_intent(&self, wanted: Wanted<'_>) -> Option<AppIntent> {
        let listings = self.directory.apps().iter();
        let declared =
            listings.filter(|listing| listing.launchable && listing.handler(wanted).is_some());
        let mut apps: Vec<AppMetadata> = declared.map(|listing| listing.metadata.clone()).collect();
        let running = self.connections.values().filter(|c| self.takes(c, wanted));
        apps.extend(running.map(|c| c.metadata.clone()));
        let display_name = self.directory.apps().iter().find_map(|listing| {
            let name = listing.handler(wanted)?.display_name.as_ref()?;
            let offered = apps.iter().any(|app| app.app_id == listing.id.as_str());
            offered.then(|| name.clone())
        });
        let intent = IntentMetadata {
            name: wanted.intent.to_owned(),
            display_name,
        };
        (!apps.is_empty()).then_some(AppIntent { apps, intent })
    }

    /// Whether `connection` takes `wanted` now: it listens for the intent, and its app takes
    /// what is wanted (see [`crate::directory::Listing::takes`]).
    pub(crate) fn takes(&self, connection: &Connection, wanted: Wanted<'_>) -> bool {
        connection.listens_for_intent(wanted.intent, wanted.context_type)
            && (self.directory.find(&connection.metadata.app_id))
                .is_some_and(|listing| listing.takes(wanted))
    }
}

/// The type of a context an app sent.
fn context_type(context: &Context) -> Result<&str, ResolveError> {
    delivery::context_type(context).map_err(|_| ResolveError::MalformedContext)
}
