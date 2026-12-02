//! Private channels with two members.

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, Timestamp};
use serde_json::{Value, json};

use super::*;
use crate::{Directory, Input};

/// A message the agent sent: the instance it went to, and the message as JSON.
type Sent = (String, Value);

/// Instances `a` and `b`, both members of the private channel `a` created. Only intent
/// results hand a private channel over, so `b` is admitted directly.
struct Members {
    agent: Agent,
    ids: SequentialIdGen,
    channel: String,
}

impl Members {
    fn new() -> Self {
        let text = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
            {"appId": "app", "title": "App", "type": "web", "details": {"url": "app.html"}}]}"#;
        let location = url::Url::parse("file:///qordia.json").unwrap();
        let manifest = qordia_manifest::parse(text.as_bytes(), &location).unwrap();
        let agent = Agent::new(Directory::new(&manifest));
        let (ids, channel) = (SequentialIdGen::new(), String::new());
        let mut members = Self {
            agent,
            ids,
            channel,
        };
        members.connect("a");
        members.connect("b");
        let created = members.send("a", "createPrivateChannelRequest", &json!({}));
        let id = &created[0].1["payload"]["privateChannel"]["id"];
        members.channel = id.as_str().unwrap().to_owned();
        let channel = members.agent.channels.get_mut(&members.channel).unwrap();
        let Kind::Private(ids) = &mut channel.kind else {
            panic!("not private")
        };
        ids.insert(instance("b"));
        members
    }

    fn run(&mut self, input: Input<'_>) -> Vec<Sent> {
        let now = Timestamp::from_millis(0);
        let outbox = self.agent.handle(now, &self.ids, input).unwrap();
        let json = |m| serde_json::to_value(m).unwrap();
        let messages = outbox.messages().iter();
        messages.map(|(to, m)| (to.to_string(), json(m))).collect()
    }

    fn connect(&mut self, name: &str) -> Vec<Sent> {
        let app = AppId::parse("app").unwrap();
        self.run(Input::Connected {
            instance: instance(name),
            app,
        })
    }

    fn send(&mut self, from: &str, kind: &str, payload: &Value) -> Vec<Sent> {
        let meta = json!({ "requestUuid": "r", "timestamp": "2026-12-02T00:00:00Z" });
        let json = json!({ "type": kind, "meta": meta, "payload": payload }).to_string();
        self.run(Input::Message {
            from: &instance(from),
            json: &json,
        })
    }

    fn listen(&mut self, from: &str, context_type: &Value) -> Vec<Sent> {
        let payload = json!({ "channelId": self.channel, "contextType": context_type });
        self.send(from, "addContextListenerRequest", &payload)
    }

    fn watch(&mut self, from: &str, event: &Value) -> Vec<Sent> {
        let payload = json!({ "privateChannelId": self.channel, "listenerType": event });
        self.send(from, "privateChannelAddEventListenerRequest", &payload)
    }

    fn leave(&mut self, from: &str) -> Vec<Sent> {
        let payload = json!({ "channelId": self.channel });
        self.send(from, "privateChannelDisconnectRequest", &payload)
    }

    /// The error `from` gets reading the channel's context, or null when it can.
    fn error(&mut self, from: &str) -> Value {
        let payload = json!({ "channelId": self.channel, "contextType": null });
        let sent = self.send(from, "getCurrentContextRequest", &payload);
        sent[0].1["payload"]["error"].clone()
    }
}

fn instance(name: &str) -> InstanceId {
    InstanceId::parse(name).unwrap()
}

/// Each message's recipient and type.
fn kinds(sent: &[Sent]) -> Vec<(&str, &str)> {
    sent.iter()
        .map(|(to, m)| (to.as_str(), m["type"].as_str().unwrap_or("")))
        .collect()
}

#[test]
fn members_hear_of_each_other_adding_and_removing_context_listeners() {
    let mut members = Members::new();
    members.watch("b", &Value::Null);
    let id = members.channel.clone();
    let added = members.listen("a", &json!("fdc3.instrument"));
    assert_eq!(
        kinds(&added),
        [
            ("b", "privateChannelOnAddContextListenerEvent"),
            ("a", "addContextListenerResponse"),
        ]
    );
    let payload = json!({ "privateChannelId": id, "contextType": "fdc3.instrument" });
    assert_eq!(added[0].1["payload"], payload);
    let all = members.listen("a", &Value::Null);
    assert_eq!(
        all[0].1["payload"],
        json!({ "privateChannelId": id, "contextType": null })
    );

    let uuid = json!({ "listenerUUID": added[1].1["payload"]["listenerUUID"] });
    let removed = members.send("a", "contextListenerUnsubscribeRequest", &uuid);
    assert_eq!(
        kinds(&removed),
        [
            ("b", "privateChannelOnUnsubscribeEvent"),
            ("a", "contextListenerUnsubscribeResponse"),
        ]
    );
    assert_eq!(removed[0].1["payload"], payload);
}

#[test]
fn a_member_that_starts_watching_hears_of_the_listeners_already_there() {
    let mut members = Members::new();
    let id = members.channel.clone();
    members.listen("a", &json!("fdc3.price"));
    members.listen("b", &Value::Null);
    let unsubscribes = members.watch("b", &json!("unsubscribe"));
    let response = ("b", "privateChannelAddEventListenerResponse");
    assert_eq!(kinds(&unsubscribes), [response]);
    let adds = members.watch("b", &json!("addContextListener"));
    let replayed = ("b", "privateChannelOnAddContextListenerEvent");
    assert_eq!(kinds(&adds), [response, replayed]);
    let payload = json!({ "privateChannelId": id, "contextType": "fdc3.price" });
    assert_eq!(adds[1].1["payload"], payload);
    assert_eq!(
        kinds(&members.watch("b", &Value::Null)),
        [response, replayed]
    );
}

#[test]
fn members_hear_only_the_events_they_watch() {
    let mut members = Members::new();
    members.watch("b", &json!("disconnect"));
    assert_eq!(members.listen("a", &Value::Null).len(), 1);
    let left = members.leave("a");
    assert_eq!(
        kinds(&left),
        [
            ("b", "privateChannelOnDisconnectEvent"),
            ("a", "privateChannelDisconnectResponse"),
        ]
    );
    let id = members.channel.clone();
    assert_eq!(left[0].1["payload"], json!({ "privateChannelId": id }));
}

#[test]
fn a_member_that_leaves_drops_its_listeners_and_the_last_takes_the_channel() {
    let mut members = Members::new();
    members.watch("a", &Value::Null);
    members.watch("b", &Value::Null);
    members.listen("a", &json!("fdc3.instrument"));
    members.listen("a", &Value::Null);
    assert_eq!(
        kinds(&members.leave("a")),
        [
            ("b", "privateChannelOnUnsubscribeEvent"),
            ("b", "privateChannelOnUnsubscribeEvent"),
            ("b", "privateChannelOnDisconnectEvent"),
            ("a", "privateChannelDisconnectResponse"),
        ]
    );
    assert_eq!(members.error("a"), "AccessDenied");
    assert_eq!(members.error("b"), Value::Null);
    // `a` dropped its event listener with the channel, so it does not hear `b` leave.
    assert_eq!(
        kinds(&members.leave("b")),
        [("b", "privateChannelDisconnectResponse")]
    );
    assert_eq!(members.error("b"), "NoChannelFound");
}

#[test]
fn closing_or_reloading_an_instance_leaves_its_private_channels() {
    for reload in [false, true] {
        let mut members = Members::new();
        members.watch("b", &Value::Null);
        members.listen("a", &Value::Null);
        let sent = if reload {
            members.connect("a")
        } else {
            members.run(Input::Disconnected {
                instance: &instance("a"),
            })
        };
        assert_eq!(
            kinds(&sent),
            [
                ("b", "privateChannelOnUnsubscribeEvent"),
                ("b", "privateChannelOnDisconnectEvent"),
            ]
        );
        assert_eq!(members.error("b"), Value::Null, "b is still in the channel");
    }
}
