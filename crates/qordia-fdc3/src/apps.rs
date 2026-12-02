//! Requests about apps and the agent itself: opening apps, finding their instances, and
//! describing them.

use std::ops::ControlFlow::{self, Break, Continue};

use qordia_core::{InstanceId, Limit};
use qordia_types::fdc3::{
    AgentResponse, AppIdentifier, AppMetadata, AppRequest, AppRequestMeta,
    FindInstancesResponsePayload, FindInstancesSuccessResponsePayload,
    GetAppMetadataErrorResponsePayload, GetAppMetadataResponsePayload,
    GetAppMetadataSuccessResponsePayload, GetInfoResponsePayload, GetInfoSuccessResponsePayload,
    ImplementationMetadata, ImplementationMetadataOptionalFeatures, OpenError, OpenRequestPayload,
    ResolveError,
};

use crate::agent::Agent;
use crate::channel;
use crate::waiting::Waiting;
use crate::wire::Turn;

impl Agent {
    /// Answers a request about apps, or gives the request back. `None` means the answer
    /// comes later.
    pub(crate) fn apps_request(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: AppRequest,
    ) -> ControlFlow<Option<AgentResponse>, AppRequest> {
        Break(Some(match request {
            AppRequest::FindInstancesRequest { meta, payload } => {
                AgentResponse::FindInstancesResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.instances(&payload.app.app_id),
                }
            }
            AppRequest::GetAppMetadataRequest { meta, payload } => {
                AgentResponse::GetAppMetadataResponse {
                    meta: self.reply(turn, from, &meta),
                    payload: self.app_metadata(&payload.app),
                }
            }
            AppRequest::OpenRequest { meta, payload } => {
                if let Err(error) = self.open(turn, from, &meta, payload) {
                    self.answer_open(turn, from, &meta, Err(error));
                }
                return Break(None);
            }
            other => return Continue(other),
        }))
    }

    /// `findInstances`: the connected instances of `app_id`, none for an app the desk lacks.
    fn instances(&self, app_id: &str) -> FindInstancesResponsePayload {
        let metadata = self.connections.values().map(|c| &c.metadata);
        let app_identifiers = metadata.filter(|m| m.app_id == app_id).cloned().collect();
        FindInstancesSuccessResponsePayload { app_identifiers }.into()
    }

    /// `getAppMetadata`: an app, or one of its connected instances.
    fn app_metadata(&self, app: &AppIdentifier) -> GetAppMetadataResponsePayload {
        match self.describe(app) {
            Ok(app_metadata) => GetAppMetadataSuccessResponsePayload { app_metadata }.into(),
            Err(error) => GetAppMetadataErrorResponsePayload {
                error: error.into(),
            }
            .into(),
        }
    }

    fn describe(&self, app: &AppIdentifier) -> Result<AppMetadata, ResolveError> {
        let Some(instance) = &app.instance_id else {
            let found = self.directory.find(&app.app_id);
            let listing = found.ok_or(ResolveError::TargetAppUnavailable)?;
            return Ok(listing.metadata.clone());
        };
        let instance = InstanceId::parse(instance).ok();
        let connection = instance.and_then(|id| self.connections.get(&id));
        let metadata = connection.map(|c| &c.metadata);
        let metadata = metadata.filter(|m| m.app_id == app.app_id);
        metadata
            .cloned()
            .ok_or(ResolveError::TargetInstanceUnavailable)
    }

    /// `open`: launches a new instance of the app. It is answered once the instance connects
    /// and, when there is a context, once the instance listens for it.
    fn open(
        &mut self,
        turn: &mut Turn<'_>,
        from: &InstanceId,
        request: &AppRequestMeta,
        payload: OpenRequestPayload,
    ) -> Result<(), OpenError> {
        let found = self.directory.find(&payload.app.app_id);
        let app = found.ok_or(OpenError::AppNotFound)?.id.clone();
        let context = payload.context.map(channel::check).transpose();
        let context = context.map_err(|_| OpenError::MalformedContext)?;
        let origin = self.identify(from).ok_or(OpenError::ErrorOnLaunch)?;
        let pending = Limit::PendingDeliveries.check(self.waiting.len() + 1);
        let room = pending.and(Limit::Windows.check(self.instances_held() + 1));
        room.map_err(|_| OpenError::ErrorOnLaunch)?;
        let instance = turn.launch(app.clone());
        self.waiting.push(Waiting {
            started: turn.now(),
            from: from.clone(),
            request: request.clone(),
            origin,
            instance,
            app,
            context,
        });
        Ok(())
    }
}

/// `getInfo`: who the agent is, what it supports, and who is asking (`caller`).
pub(crate) fn info(caller: &AppMetadata) -> GetInfoResponsePayload {
    let implementation_metadata = ImplementationMetadata {
        app_metadata: caller.clone(),
        fdc3_version: "2.2".to_owned(),
        optional_features: ImplementationMetadataOptionalFeatures {
            desktop_agent_bridging: false,
            originating_app_metadata: true,
            user_channel_membership_ap_is: true,
        },
        provider: "Qordia".to_owned(),
        provider_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
    };
    GetInfoSuccessResponsePayload {
        implementation_metadata,
    }
    .into()
}
