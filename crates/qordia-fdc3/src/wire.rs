//! The wire protocol: reading what apps send, and stamping what the agent sends.

use std::sync::Arc;

use qordia_core::{Id, IdGen, IdKind, InstanceId, Limit, Timestamp};
use qordia_types::fdc3::{
    self, AgentEvent, AgentEventMeta, AgentResponse, AgentResponseMeta, AgentResponsePayload,
    AppIdentifier, AppRequest, AppRequestMeta,
};
use serde::Deserialize;

use crate::agent::{AgentMessage, Outbox, Rejection};

/// Reads a message from an app.
///
/// # Errors
///
/// [`Rejection::Limit`] for a message over [`Limit::MessageBytes`], and
/// [`Rejection::Malformed`] for one that is not an FDC3 request, with its `type` and
/// `requestUuid` when they can be read.
pub(crate) fn decode(json: &str) -> Result<AppRequest, Rejection> {
    Limit::MessageBytes.check(json.len())?;
    serde_json::from_str(json).map_err(|error| malformed(json, error.to_string()))
}

/// Rejects `json` for `reason`, naming its `type` and `requestUuid` when they can be read.
pub(crate) fn malformed(json: &str, reason: String) -> Rejection {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(rename = "type")]
        kind: Option<String>,
        meta: Option<Meta>,
    }
    #[derive(Deserialize)]
    struct Meta {
        #[serde(rename = "requestUuid")]
        request_uuid: Option<String>,
    }
    let envelope = serde_json::from_str::<Envelope>(json).ok();
    let (kind, meta) = envelope.map_or((None, None), |e| (e.kind, e.meta));
    Rejection::Malformed {
        kind,
        request_uuid: meta.and_then(|m| m.request_uuid),
        reason,
    }
}

/// The payload of a response with nothing to return.
pub(crate) fn empty() -> AgentResponsePayload {
    AgentResponsePayload::Variant0(serde_json::Map::new())
}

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
}

impl<'a> Turn<'a> {
    pub(crate) fn new(now: Timestamp, ids: &'a dyn IdGen) -> Self {
        Self {
            now,
            ids,
            outbox: Outbox::default(),
        }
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

    pub(crate) fn send_response(&mut self, to: &InstanceId, response: AgentResponse) {
        self.outbox.push(to.clone(), response.into());
    }

    pub(crate) fn send_event(&mut self, to: &InstanceId, event: &Arc<AgentEvent>) {
        self.outbox
            .push(to.clone(), AgentMessage::Event(Arc::clone(event)));
    }

    pub(crate) fn into_outbox(self) -> Outbox {
        self.outbox
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_request_names_its_type_and_uuid_when_readable() {
        let json = r#"{ "type": "getInfoRequest", "payload": {}, "x": 1,
            "meta": { "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" } }"#;
        let Err(Rejection::Malformed {
            kind,
            request_uuid,
            reason,
        }) = decode(json)
        else {
            panic!("not refused");
        };
        assert_eq!(kind.as_deref(), Some("getInfoRequest"));
        assert_eq!(request_uuid.as_deref(), Some("r1"));
        assert!(reason.starts_with("unknown field `x`"), "{reason}");
        let Err(Rejection::Malformed { kind, .. }) = decode("[1]") else {
            panic!("not refused");
        };
        assert_eq!(kind, None);
    }

    #[test]
    fn a_message_over_the_cap_is_refused_before_it_is_read() {
        let padding = " ".repeat(Limit::MessageBytes.max());
        let rejection = decode(&format!("{{}}{padding}")).unwrap_err();
        assert!(matches!(rejection, Rejection::Limit(_)), "{rejection}");
    }
}
