//! The wire protocol, for every transport: reading what apps send, and writing what the agent
//! sends.

use std::sync::Arc;

use qordia_core::Limit;
use qordia_types::fdc3::{
    AddContextListenerRequestPayload, AgentEvent, AgentResponse, AgentResponsePayload, AntiReplay,
    AppIdentifier, AppProvidableContextMetadata, AppRequest, ChannelError, ContextMetadata,
    DetachedSignature, PrivateChannelOnAddContextListenerEventPayload,
    PrivateChannelOnUnsubscribeEventPayload,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::Rejection;
use crate::context_types::ContextTypes;
use crate::turn::Turn;

/// A message the agent sends: a response to a request, or an event.
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub enum AgentMessage {
    /// The answer to one request.
    Response(Box<AgentResponse>),
    /// Something the instance listens for. One event can go to many instances.
    Event(Arc<AgentEvent>),
}

/// Reads a message from an app.
///
/// # Errors
///
/// [`Rejection::Limit`] for a message over [`Limit::MessageBytes`], and
/// [`Rejection::Malformed`] for one that is not an FDC3 request, with its `type` and
/// `requestUuid` when they can be read.
pub(crate) fn decode(json: &str) -> Result<AppRequest, Rejection> {
    Limit::MessageBytes.check(json.len())?;
    serde_json::from_str(json).map_err(|error| malformed(json, &error.to_string()))
}

/// What a message from an app is, for a developer: its type, and what it is about (its intent,
/// context types and channel), as far as they can be read. `None` for a heartbeat's
/// acknowledgement, and for a message too large or not JSON.
#[must_use]
pub fn summary(json: &str) -> Option<(String, String)> {
    Limit::MessageBytes.check(json.len()).ok()?;
    let message: Value = serde_json::from_str(json).ok()?;
    let text = |at: &str| message.pointer(at).and_then(Value::as_str);
    let kind = text("/type").unwrap_or_default();
    if !shown(kind) {
        return None;
    }
    let listed = message
        .pointer("/payload/contextTypes")
        .and_then(Value::as_array);
    let listed = listed.into_iter().flatten().filter_map(Value::as_str);
    let about = [
        "/payload/intent",
        "/payload/context/type",
        "/payload/contextType",
    ]
    .map(text);
    let about = about.into_iter().flatten().chain(listed);
    let about: Vec<&str> = about.chain(text("/payload/channelId")).collect();
    Some((kind.to_owned(), about.join(" ")))
}

/// Whether developers and traces see a message of type `kind`: all but a heartbeat's
/// acknowledgement, which the agent needs nothing for.
fn shown(kind: &str) -> bool {
    kind != "heartbeatAcknowledgementRequest"
}

/// The type of a message from an app, such as `broadcastRequest`, for a trace of it. `None` for a
/// heartbeat's acknowledgement, and for a message too large, not JSON or with no type.
#[must_use]
pub fn request_type(json: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Typed {
        #[serde(rename = "type")]
        kind: String,
    }
    Limit::MessageBytes.check(json.len()).ok()?;
    let kind = serde_json::from_str::<Typed>(json).ok()?.kind;
    shown(&kind).then_some(kind)
}

/// Rejects `json` for `reason`, naming its `type` and `requestUuid` when they can be read.
pub(crate) fn malformed(json: &str, reason: &str) -> Rejection {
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
        kind: kind.as_deref().map(cut),
        request_uuid: meta.and_then(|m| m.request_uuid).as_deref().map(cut),
        reason: cut(reason),
    }
}

/// `text` cut to [`Limit::ErrorMessageChars`] characters, since it may echo a whole message.
fn cut(text: &str) -> String {
    Limit::ErrorMessageChars.cut(text)
}

/// The metadata of a context that `source` sent, with what the app `said` about it. FDC3 lets an
/// app say these four things; the agent decides the rest.
pub(crate) fn context_metadata(
    turn: &Turn<'_>,
    source: AppIdentifier,
    said: Option<AppProvidableContextMetadata>,
) -> ContextMetadata {
    let mut said = said.map_or(Value::Null, |said| said.0);
    let mut take = |field: &str| said.get_mut(field).map(Value::take);
    let trace_id = take("traceId").and_then(|id| id.as_str().map(str::to_owned));
    let trace_id = trace_id.unwrap_or_else(|| turn.uuid());
    turn.stamped(&trace_id);
    ContextMetadata {
        anti_replay: take("antiReplay").map(AntiReplay),
        custom: take("custom"),
        signature: take("signature").map(DetachedSignature),
        source,
        timestamp: turn.now().to_iso8601(),
        trace_id,
    }
}

/// The channel and the context types a context listener is for.
///
/// # Errors
///
/// `InvalidArguments` for an empty list of types, or one that is too long.
pub(crate) fn listener_scope(
    payload: AddContextListenerRequestPayload,
) -> Result<(Option<String>, ContextTypes), ChannelError> {
    let (channel, types) = match payload {
        AddContextListenerRequestPayload::Variant0 {
            channel_id,
            context_type,
        } => (channel_id, context_type.into_iter().collect()),
        AddContextListenerRequestPayload::Variant1 { context_types, .. }
            if context_types.is_empty() =>
        {
            return Err(ChannelError::InvalidArguments);
        }
        AddContextListenerRequestPayload::Variant1 {
            channel_id,
            context_types,
        } => (channel_id, context_types),
    };
    let types = ContextTypes::new(types).map_err(|_| ChannelError::InvalidArguments)?;
    Ok((channel, types))
}

/// A listener for `types` was added to the private channel `private_channel_id`.
pub(crate) fn listener_added(
    types: &ContextTypes,
    private_channel_id: String,
) -> PrivateChannelOnAddContextListenerEventPayload {
    match types.as_slice() {
        several @ [_, _, ..] => PrivateChannelOnAddContextListenerEventPayload::Variant1 {
            context_types: several.to_vec(),
            private_channel_id,
        },
        one => PrivateChannelOnAddContextListenerEventPayload::Variant0 {
            context_type: one.first().cloned(),
            private_channel_id,
        },
    }
}

/// A listener for `types` was removed from the private channel `private_channel_id`.
pub(crate) fn listener_removed(
    types: &ContextTypes,
    private_channel_id: String,
) -> PrivateChannelOnUnsubscribeEventPayload {
    match types.as_slice() {
        several @ [_, _, ..] => PrivateChannelOnUnsubscribeEventPayload::Variant1 {
            context_types: several.to_vec(),
            private_channel_id,
        },
        one => PrivateChannelOnUnsubscribeEventPayload::Variant0 {
            context_type: one.first().cloned(),
            private_channel_id,
        },
    }
}

/// The payload of a response that returns nothing but whether the request was `done`.
pub(crate) fn done(done: Result<(), ChannelError>) -> AgentResponsePayload {
    match done {
        Ok(()) => empty(),
        Err(error) => AgentResponsePayload::Variant1 {
            error: error.into(),
        },
    }
}

/// The payload of a response with nothing to return.
pub(crate) fn empty() -> AgentResponsePayload {
    AgentResponsePayload::Variant0(serde_json::Map::new())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn private_channel_events_name_one_type_as_the_proxy_reads_it() {
        for (types, named) in [
            (vec![], json!({ "contextType": null })),
            (vec!["a"], json!({ "contextType": "a" })),
            (vec!["a", "b"], json!({ "contextTypes": ["a", "b"] })),
        ] {
            let types = types.into_iter().map(str::to_owned).collect();
            let types = ContextTypes::new(types).unwrap();
            let mut expected = named;
            expected["privateChannelId"] = json!("p");
            let added = listener_added(&types, "p".to_owned());
            assert_eq!(serde_json::to_value(added).unwrap(), expected);
            let removed = listener_removed(&types, "p".to_owned());
            assert_eq!(serde_json::to_value(removed).unwrap(), expected);
        }
    }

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
    fn a_rejection_cuts_what_the_app_sent() {
        let long = "x".repeat(Limit::ErrorMessageChars.max() + 1);
        let json = format!(r#"{{ "type": "{long}", "meta": {{ "requestUuid": "{long}" }} }}"#);
        let Err(Rejection::Malformed {
            kind,
            request_uuid,
            reason,
        }) = decode(&json)
        else {
            panic!("not refused");
        };
        let max = Limit::ErrorMessageChars.max();
        assert_eq!(kind.map(|k| k.len()), Some(max));
        assert_eq!(request_uuid.map(|r| r.len()), Some(max));
        assert!(reason.chars().count() <= max);
    }

    #[test]
    fn a_summary_names_a_message_and_what_it_is_about_as_far_as_it_can() {
        let of = |payload: Value| summary(&json!({ "type": "t", "payload": payload }).to_string());
        let said = |what: &str, about: &str| Some((what.to_owned(), about.to_owned()));
        let broadcast = json!({ "channelId": "c", "context": { "type": "fdc3.instrument" } });
        assert_eq!(of(broadcast), said("t", "fdc3.instrument c"));
        let listen = json!({ "intent": "ViewChart", "contextTypes": ["a", "b"] });
        assert_eq!(of(listen), said("t", "ViewChart a b"));
        assert_eq!(of(json!({ "context": "AAPL", "intent": 7 })), said("t", ""));
        assert_eq!(summary(r#"{ "payload": null }"#), said("", ""));
        let heartbeat = r#"{ "type": "heartbeatAcknowledgementRequest", "payload": {} }"#;
        assert_eq!(summary(heartbeat), None);
        assert_eq!(summary("{"), None);
        let padding = " ".repeat(Limit::MessageBytes.max());
        assert_eq!(summary(&format!("{{}}{padding}")), None);
    }

    #[test]
    fn a_message_over_the_cap_is_refused_before_it_is_read() {
        let padding = " ".repeat(Limit::MessageBytes.max());
        let rejection = decode(&format!("{{}}{padding}")).unwrap_err();
        assert!(matches!(rejection, Rejection::Limit(_)), "{rejection}");
    }
}
