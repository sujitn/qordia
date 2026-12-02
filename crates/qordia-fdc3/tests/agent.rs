//! The agent through its public API, with fake ids and a fixed clock.
#![cfg(test)]

use std::cell::RefCell;

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, Classify, ErrorCode, InstanceId, Limit, Timestamp};
use qordia_fdc3::{Agent, AgentMessage, Directory, Input, Outbox, Rejection, Transport};
use serde_json::{Value, json};
use url::Url;

const NOW: Timestamp = Timestamp::from_millis(1_796_211_045_123);

struct Desk {
    agent: Agent,
    ids: SequentialIdGen,
}

impl Desk {
    fn new() -> Self {
        let text = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
            {"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"},
             "version": "2.1.0", "tooltip": "Trades", "icons": [{"src": "https://acme.example/b.png"}]}
        ]}"#;
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let manifest = qordia_manifest::parse(text.as_bytes(), &location).unwrap();
        Self {
            agent: Agent::new(Directory::new(&manifest)),
            ids: SequentialIdGen::new(),
        }
    }

    fn handle(&mut self, input: Input<'_>) -> Result<Outbox, Rejection> {
        self.agent.handle(NOW, &self.ids, input)
    }

    fn connect(&mut self, instance: &str, app: &str) -> InstanceId {
        let instance = InstanceId::parse(instance).unwrap();
        let app = AppId::parse(app).unwrap();
        self.handle(Input::Connected {
            instance: instance.clone(),
            app,
        })
        .unwrap();
        instance
    }

    fn send(&mut self, from: &InstanceId, json: &str) -> Result<Outbox, Rejection> {
        self.handle(Input::Message { from, json })
    }

    /// Sends a request and returns the one message the agent answers with, as JSON.
    fn ask(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Value {
        let json = request(kind, payload).to_string();
        let outbox = self.send(from, &json).unwrap();
        let [(to, message)] = outbox.messages() else {
            panic!("expected one message, got {:?}", outbox.messages());
        };
        assert_eq!(to, from);
        serde_json::to_value(message).unwrap()
    }
}

fn request(kind: &str, payload: &Value) -> Value {
    json!({
        "type": kind,
        "meta": { "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" },
        "payload": payload,
    })
}

#[test]
fn get_info_describes_the_agent_and_the_caller() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let answer = desk.ask(&blotter, "getInfoRequest", &json!({}));
    assert_eq!(answer["type"], "getInfoResponse");
    assert_eq!(answer["meta"]["requestUuid"], "r1");
    assert_eq!(answer["meta"]["timestamp"], "2026-12-02T11:30:45.123Z");
    assert_eq!(
        answer["meta"]["source"],
        json!({ "appId": "blotter", "instanceId": "b1" })
    );
    let info = &answer["payload"]["implementationMetadata"];
    assert_eq!(info["fdc3Version"], "2.2");
    assert_eq!(info["provider"], "Qordia");
    assert_eq!(info["optionalFeatures"]["DesktopAgentBridging"], false);
    assert_eq!(
        info["appMetadata"],
        json!({
            "appId": "blotter", "instanceId": "b1", "title": "Blotter", "version": "2.1.0",
            "tooltip": "Trades", "icons": [{ "src": "https://acme.example/b.png" }]
        })
    );
}

#[test]
fn an_instance_on_no_channel_gets_an_explicit_null() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let answer = desk.ask(&blotter, "getCurrentChannelRequest", &json!({}));
    assert_eq!(answer["payload"], json!({ "channel": null }));
}

#[test]
fn event_listeners_are_added_and_removed() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let added = desk.ask(
        &blotter,
        "addEventListenerRequest",
        &json!({ "type": "USER_CHANNEL_CHANGED" }),
    );
    let uuid = added["payload"]["listenerUUID"].clone();
    assert!(uuid.is_string(), "{added}");
    let removed = desk.ask(
        &blotter,
        "eventListenerUnsubscribeRequest",
        &json!({ "listenerUUID": uuid }),
    );
    assert_eq!(removed["type"], "eventListenerUnsubscribeResponse");
    assert_eq!(removed["payload"], json!({}));
}

#[test]
fn an_instance_holds_at_most_the_listener_cap() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    for _ in 0..Limit::ListenersPerInstance.max() {
        let added = desk.ask(
            &blotter,
            "addEventListenerRequest",
            &json!({ "type": null }),
        );
        assert!(added["payload"]["listenerUUID"].is_string(), "{added}");
    }
    let refused = desk.ask(
        &blotter,
        "addEventListenerRequest",
        &json!({ "type": null }),
    );
    assert_eq!(refused["payload"], json!({ "error": "CreationFailed" }));
}

#[test]
fn at_most_the_window_cap_of_instances_connect() {
    let mut desk = Desk::new();
    for n in 0..Limit::Windows.max() {
        desk.connect(&format!("i{n}"), "blotter");
    }
    let extra = Input::Connected {
        instance: InstanceId::parse("extra").unwrap(),
        app: AppId::parse("blotter").unwrap(),
    };
    let rejection = desk.handle(extra).unwrap_err();
    assert!(matches!(rejection, Rejection::Limit(_)));
    assert_eq!(rejection.code(), ErrorCode::LimitExceeded);
    // A reload of a connected instance is not a new one.
    desk.connect("i0", "blotter");
}

#[test]
fn only_apps_in_the_manifest_connect() {
    let mut desk = Desk::new();
    let chart = Input::Connected {
        instance: InstanceId::parse("c1").unwrap(),
        app: AppId::parse("chart").unwrap(),
    };
    let rejection = desk.handle(chart).unwrap_err();
    assert_eq!(rejection.to_string(), "the manifest has no app `chart`");
    assert_eq!(rejection.code(), ErrorCode::NotFound);
}

#[test]
fn only_connected_instances_are_heard() {
    let mut desk = Desk::new();
    let stranger = InstanceId::parse("x1").unwrap();
    let json = request("getInfoRequest", &json!({})).to_string();
    let rejection = desk.send(&stranger, &json).unwrap_err();
    assert_eq!(rejection, Rejection::NotConnected(stranger));
    let blotter = desk.connect("b1", "blotter");
    desk.handle(Input::Disconnected { instance: &blotter })
        .unwrap();
    let rejection = desk.send(&blotter, &json).unwrap_err();
    assert_eq!(rejection.to_string(), "instance b1 is not connected");
}

#[test]
fn a_malformed_request_is_rejected_with_the_reason() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let json = json!({ "type": "nopeRequest", "meta": { "requestUuid": "r9" } }).to_string();
    let rejection = desk.send(&blotter, &json).unwrap_err();
    let text = rejection.to_string();
    assert!(
        text.starts_with("malformed nopeRequest (requestUuid r9): unknown variant"),
        "{text}"
    );
    assert_eq!(rejection.code(), ErrorCode::InvalidInput);
}

#[test]
fn an_outbox_is_delivered_in_order() {
    struct Recorder(RefCell<Vec<(String, Value)>>);
    impl Transport for Recorder {
        fn send(&self, instance: &InstanceId, message: &AgentMessage) {
            let message = serde_json::to_value(message).unwrap();
            self.0.borrow_mut().push((instance.to_string(), message));
        }
    }
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let json = request("getInfoRequest", &json!({})).to_string();
    let outbox = desk.send(&blotter, &json).unwrap();
    let recorder = Recorder(RefCell::new(Vec::new()));
    outbox.deliver(&recorder);
    let sent = recorder.0.into_inner();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "b1");
    assert_eq!(sent[0].1["type"], "getInfoResponse");
}
