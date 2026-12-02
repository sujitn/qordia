//! Requests about apps and the agent itself.

use qordia_types::fdc3::{
    AppMetadata, GetInfoResponsePayload, GetInfoSuccessResponsePayload, ImplementationMetadata,
    ImplementationMetadataOptionalFeatures,
};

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
