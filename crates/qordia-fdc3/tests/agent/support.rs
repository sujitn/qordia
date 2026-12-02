//! A desk of two apps, blotter and chart, on the agent, with fake ids and a fixed clock.

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_fdc3::{Agent, Directory, Input, Outbox, Rejection};
use serde_json::{Value, json};
use url::Url;

pub(crate) const NOW: Timestamp = Timestamp::from_millis(1_796_211_045_123);

/// A message the agent sent: the instance it went to, and the message as JSON.
pub(crate) type Sent = (String, Value);

pub(crate) struct Desk {
    agent: Agent,
    ids: SequentialIdGen,
}

impl Desk {
    pub(crate) fn new() -> Self {
        let text = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
            {"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"},
             "version": "2.1.0", "tooltip": "Trades", "icons": [{"src": "https://acme.example/b.png"}]},
            {"appId": "chart", "title": "Chart", "type": "web", "details": {"url": "chart/index.html"}}
        ]}"#;
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let manifest = qordia_manifest::parse(text.as_bytes(), &location).unwrap();
        Self {
            agent: Agent::new(Directory::new(&manifest)),
            ids: SequentialIdGen::new(),
        }
    }

    pub(crate) fn handle(&mut self, input: Input<'_>) -> Result<Outbox, Rejection> {
        self.agent.handle(NOW, &self.ids, input)
    }

    pub(crate) fn connect(&mut self, instance: &str, app: &str) -> InstanceId {
        let instance = InstanceId::parse(instance).unwrap();
        let app = AppId::parse(app).unwrap();
        self.handle(Input::Connected {
            instance: instance.clone(),
            app,
        })
        .unwrap();
        instance
    }

    /// Closes `instance`, returning what the agent sent the others.
    pub(crate) fn close(&mut self, instance: &InstanceId) -> Vec<Sent> {
        sent(&self.handle(Input::Disconnected { instance }).unwrap())
    }

    pub(crate) fn send(&mut self, from: &InstanceId, json: &str) -> Result<Outbox, Rejection> {
        self.handle(Input::Message { from, json })
    }

    /// Sends a request and returns everything the agent sent.
    pub(crate) fn post(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Vec<Sent> {
        sent(
            &self
                .send(from, &request(kind, payload).to_string())
                .unwrap(),
        )
    }

    /// Sends a request and returns the one message the agent answers with.
    pub(crate) fn ask(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Value {
        let [(to, message)] = <[Sent; 1]>::try_from(self.post(from, kind, payload))
            .unwrap_or_else(|all| panic!("expected one message, got {all:?}"));
        assert_eq!(to, from.as_str());
        message
    }

    /// Sends a request and returns the error it is answered with, or null.
    pub(crate) fn error(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Value {
        self.ask(from, kind, payload)["payload"]["error"].clone()
    }

    /// Connects a blotter, `b1`, and a chart, `c1`.
    pub(crate) fn blotter_and_chart(&mut self) -> (InstanceId, InstanceId) {
        (self.connect("b1", "blotter"), self.connect("c1", "chart"))
    }

    /// Creates the app channel `id` from `from`.
    pub(crate) fn app_channel(&mut self, from: &InstanceId, id: &str) {
        let created = self.ask(
            from,
            "getOrCreateChannelRequest",
            &json!({ "channelId": id }),
        );
        assert_eq!(created["payload"]["channel"]["type"], "app", "{created}");
    }
}

pub(crate) fn request(kind: &str, payload: &Value) -> Value {
    json!({
        "type": kind,
        "meta": { "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" },
        "payload": payload,
    })
}

pub(crate) fn sent(outbox: &Outbox) -> Vec<Sent> {
    let messages = outbox.messages().iter();
    messages
        .map(|(to, message)| (to.to_string(), serde_json::to_value(message).unwrap()))
        .collect()
}

/// The message types in `sent`, each with the instance it went to.
pub(crate) fn kinds<'a>(sent: &'a [Sent]) -> Vec<(&'a str, &'a str)> {
    let kind = |(to, message): &'a Sent| (to.as_str(), message["type"].as_str().unwrap_or(""));
    sent.iter().map(kind).collect()
}
