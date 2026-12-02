//! Agent events (`addEventListener`): today only an instance's user channel changing.

use std::collections::BTreeMap;

use qordia_core::Limit;
use qordia_types::fdc3::{
    AddEventListenerErrorResponsePayload, AddEventListenerResponsePayload,
    AddEventListenerSuccessResponsePayload, AgentResponsePayload, ChannelError, ErrorMessages,
    Fdc3EventType, ListenerUuid,
};

/// One instance's event listeners: listener UUID to the event it wants (`None` for all).
pub(crate) type EventListeners = BTreeMap<String, Option<Fdc3EventType>>;

/// `addEventListener`. Refused with `CreationFailed` when the instance already holds as many
/// listeners as [`Limit::ListenersPerInstance`] allows.
pub(crate) fn add(
    listeners: &mut EventListeners,
    uuid: String,
    event: Option<Fdc3EventType>,
) -> AddEventListenerResponsePayload {
    if Limit::ListenersPerInstance
        .check(listeners.len() + 1)
        .is_err()
    {
        let error = ErrorMessages::ChannelError(ChannelError::CreationFailed);
        return AddEventListenerErrorResponsePayload { error }.into();
    }
    listeners.insert(uuid.clone(), event);
    let listener_uuid = ListenerUuid(uuid);
    AddEventListenerSuccessResponsePayload { listener_uuid }.into()
}

/// `eventListenerUnsubscribe`. The listeners are the instance's own, so it cannot remove
/// another's; removing one it does not hold changes nothing.
pub(crate) fn remove(listeners: &mut EventListeners, uuid: &ListenerUuid) -> AgentResponsePayload {
    listeners.remove(&uuid.0);
    AgentResponsePayload::Variant0(serde_json::Map::new())
}
