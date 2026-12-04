//! The generated FDC3 types read and write the messages the FINOS agent proxy exchanges.
#![cfg(test)]

use qordia_types::fdc3::{AgentEvent, AgentResponse, AppRequest};
use serde_json::{Value, json};

fn meta() -> Value {
    json!({ "requestUuid": "r1", "timestamp": "2026-12-02T10:00:00.000Z" })
}

#[test]
fn a_request_is_read_by_its_type() {
    let message = json!({
        "type": "raiseIntentRequest",
        "meta": meta(),
        "payload": {
            "intent": "ViewChart",
            "context": { "type": "fdc3.instrument", "id": { "ticker": "AAPL" } },
            "app": { "appId": "chart" }
        }
    });
    let request: AppRequest = serde_json::from_value(message.clone()).unwrap();
    let AppRequest::RaiseIntentRequest { payload, .. } = &request else {
        panic!("read as {request:?}");
    };
    assert_eq!(payload.intent, "ViewChart");
    assert_eq!(payload.context["id"]["ticker"], "AAPL");
    assert_eq!(serde_json::to_value(&request).unwrap(), message);
}

#[test]
fn an_unknown_field_or_type_is_refused_with_a_reason() {
    let extra = json!({ "type": "getInfoRequest", "meta": meta(), "payload": {}, "x": 1 });
    let error = serde_json::from_value::<AppRequest>(extra).unwrap_err();
    assert!(error.to_string().contains("unknown field `x`"), "{error}");
    let unknown = json!({ "type": "WCP6Goodbye", "meta": meta(), "payload": {} });
    let error = serde_json::from_value::<AppRequest>(unknown).unwrap_err();
    assert!(
        error.to_string().contains("unknown variant `WCP6Goodbye`"),
        "{error}"
    );
}

#[test]
fn responses_and_events_carry_their_own_payloads() {
    let response = json!({
        "type": "raiseIntentResponse",
        "meta": { "requestUuid": "r1", "responseUuid": "s1", "timestamp": "2026-12-02T10:00:00.000Z" },
        "payload": { "appIntent": { "intent": { "name": "ViewChart" }, "apps": [{ "appId": "chart" }] } }
    });
    let parsed: AgentResponse = serde_json::from_value(response.clone()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), response);
    let event = json!({
        "type": "broadcastEvent",
        "meta": { "eventUuid": "e1", "timestamp": "2026-12-02T10:00:00.000Z" },
        "payload": {
            "channelId": "fdc3.channel.1",
            "context": { "type": "fdc3.instrument" },
            "metadata": {
                "source": { "appId": "blotter", "instanceId": "b1" },
                "timestamp": "2026-12-02T10:00:00.000Z",
                "traceId": "t1",
                "signature": { "protected": "e30", "signature": "x" }
            }
        }
    });
    let parsed: AgentEvent = serde_json::from_value(event.clone()).unwrap();
    assert_eq!(serde_json::to_value(&parsed).unwrap(), event);
}
