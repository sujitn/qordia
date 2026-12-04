//! Routing, as a property: whatever instances do, a broadcast reaches exactly the other
//! connected instances with a listener for its type on its channel, once each, and every
//! other request is answered to its sender alone.
//!
//! The test keeps its own record of each instance's user channel and listeners, built from
//! the requests it sends and the answers it gets, never from the agent's state.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use proptest::sample::subsequence;
use qordia_core::InstanceId;
use qordia_fdc3::Rejection;
use serde_json::{Value, json};

use crate::support::{Desk, Sent, kinds, request, sent};

const INSTANCES: [&str; 4] = ["i0", "i1", "i2", "i3"];
const CHANNELS: [&str; 4] = ["fdc3.channel.1", "fdc3.channel.2", "trades", "news"];
/// The first two of [`CHANNELS`] are user channels.
const USER_CHANNELS: usize = 2;
const TYPES: [&str; 2] = ["fdc3.instrument", "fdc3.contact"];
const MAX_OPS: usize = if cfg!(miri) { 12 } else { 80 };

#[derive(Clone, Debug)]
enum Op {
    Connect(usize),
    Close(usize),
    Join(usize, usize),
    Leave(usize),
    /// Listens on a channel, or on its user channel, for some types, or for all when empty.
    Listen(usize, Option<usize>, Vec<&'static str>),
    Unsubscribe(usize, usize),
    Broadcast(usize, usize, usize),
}

fn op() -> impl Strategy<Value = Op> {
    let at = 0..INSTANCES.len();
    let channel = 0..CHANNELS.len();
    let context_type = 0..TYPES.len();
    prop_oneof![
        2 => at.clone().prop_map(Op::Connect),
        1 => at.clone().prop_map(Op::Close),
        2 => (at.clone(), 0..USER_CHANNELS).prop_map(|(i, c)| Op::Join(i, c)),
        1 => at.clone().prop_map(Op::Leave),
        3 => (at.clone(), proptest::option::of(channel.clone()), subsequence(&TYPES, 0..=TYPES.len()))
            .prop_map(|(i, c, t)| Op::Listen(i, c, t)),
        1 => (at.clone(), 0..8_usize).prop_map(|(i, n)| Op::Unsubscribe(i, n)),
        4 => (at, channel, context_type).prop_map(|(i, c, t)| Op::Broadcast(i, c, t)),
    ]
}

/// What the test knows of one connected instance.
#[derive(Default)]
struct Known {
    user_channel: Option<&'static str>,
    /// Listener UUID, channel (`None` to follow the user channel) and context types.
    listeners: Vec<(String, Option<&'static str>, Vec<&'static str>)>,
}

impl Known {
    fn hears(&self, channel: &str, context_type: &str) -> bool {
        self.listeners.iter().any(|(_, on, wants)| {
            on.or(self.user_channel) == Some(channel)
                && (wants.is_empty() || wants.contains(&context_type))
        })
    }
}

struct Run {
    desk: Desk,
    known: BTreeMap<usize, Known>,
}

impl Run {
    fn new() -> Self {
        let mut desk = Desk::new();
        let setup = desk.connect("setup", "blotter");
        for channel in &CHANNELS[USER_CHANNELS..] {
            desk.ask(
                &setup,
                "getOrCreateChannelRequest",
                &json!({ "channelId": channel }),
            );
        }
        desk.close(&setup);
        Self {
            desk,
            known: BTreeMap::new(),
        }
    }

    /// Sends a request from instance `at`, checking it is refused when `at` is not connected.
    fn post(&mut self, at: usize, kind: &str, payload: &Value) -> Option<Vec<Sent>> {
        let from = id(at);
        let outcome = self.desk.send(&from, &request(kind, payload).to_string());
        if !self.known.contains_key(&at) {
            assert_eq!(outcome.unwrap_err(), Rejection::NotConnected(from));
            return None;
        }
        Some(sent(&outcome.unwrap()))
    }

    fn apply(&mut self, op: Op) {
        match op {
            Op::Connect(at) => {
                let app = if at % 2 == 0 { "blotter" } else { "chart" };
                self.desk.connect(INSTANCES[at], app);
                self.known.insert(at, Known::default());
            }
            Op::Close(at) => {
                assert_eq!(self.desk.close(&id(at)), []);
                self.known.remove(&at);
            }
            Op::Join(at, channel) => self.switch(at, Some(CHANNELS[channel])),
            Op::Leave(at) => self.switch(at, None),
            Op::Listen(at, channel, types) => self.listen(at, channel.map(|c| CHANNELS[c]), types),
            Op::Unsubscribe(at, n) => self.unsubscribe(at, n),
            Op::Broadcast(from, channel, context_type) => {
                self.broadcast(from, channel, context_type);
            }
        }
    }

    fn switch(&mut self, at: usize, channel: Option<&'static str>) {
        let (kind, payload) = match channel {
            Some(channel) => ("joinUserChannelRequest", json!({ "channelId": channel })),
            None => ("leaveCurrentChannelRequest", json!({})),
        };
        let Some(sent) = self.post(at, kind, &payload) else {
            return;
        };
        let response = kind.replace("Request", "Response");
        assert_eq!(
            kinds(&sent),
            [
                (INSTANCES[at], "channelChangedEvent"),
                (INSTANCES[at], response.as_str())
            ]
        );
        assert_eq!(sent[0].1["payload"], json!({ "currentChannelId": channel }));
        if let Some(known) = self.known.get_mut(&at) {
            known.user_channel = channel;
        }
    }

    fn listen(&mut self, at: usize, channel: Option<&'static str>, types: Vec<&'static str>) {
        let payload = match types[..] {
            [] => json!({ "channelId": channel, "contextType": null }),
            [one] => json!({ "channelId": channel, "contextType": one }),
            _ => json!({ "channelId": channel, "contextTypes": types }),
        };
        let Some(sent) = self.post(at, "addContextListenerRequest", &payload) else {
            return;
        };
        let [(to, answer)] = &sent[..] else {
            panic!("{sent:?}")
        };
        assert_eq!(to, INSTANCES[at]);
        let uuid = answer["payload"]["listenerUUID"]
            .as_str()
            .unwrap()
            .to_owned();
        if let Some(known) = self.known.get_mut(&at) {
            known.listeners.push((uuid, channel, types));
        }
    }

    fn unsubscribe(&mut self, at: usize, n: usize) {
        let uuid = match self.known.get_mut(&at) {
            Some(known) if n < known.listeners.len() => known.listeners.remove(n).0,
            _ => "not-held".to_owned(),
        };
        let payload = json!({ "listenerUUID": uuid });
        let Some(sent) = self.post(at, "contextListenerUnsubscribeRequest", &payload) else {
            return;
        };
        assert_eq!(
            kinds(&sent),
            [(INSTANCES[at], "contextListenerUnsubscribeResponse")]
        );
    }

    fn broadcast(&mut self, from: usize, channel: usize, context_type: usize) {
        let (channel, context_type) = (CHANNELS[channel], TYPES[context_type]);
        let context = json!({ "type": context_type });
        let payload = json!({ "channelId": channel, "context": context });
        let Some(sent) = self.post(from, "broadcastRequest", &payload) else {
            return;
        };
        let (response, events) = sent.split_last().unwrap();
        assert_eq!(
            kinds(std::slice::from_ref(response)),
            [(INSTANCES[from], "broadcastResponse")]
        );
        let expected: BTreeSet<&str> = self
            .known
            .iter()
            .filter(|(at, known)| **at != from && known.hears(channel, context_type))
            .map(|(at, _)| INSTANCES[*at])
            .collect();
        let reached: Vec<&str> = events.iter().map(|(to, _)| to.as_str()).collect();
        assert_eq!(
            reached.len(),
            expected.len(),
            "one event per instance: {reached:?}"
        );
        assert_eq!(reached.iter().copied().collect::<BTreeSet<_>>(), expected);
        for (_, event) in events {
            assert_eq!(event["type"], "broadcastEvent");
            assert_eq!(event["payload"]["channelId"], channel);
            assert_eq!(event["payload"]["context"], context);
            assert_eq!(
                event["payload"]["metadata"]["source"]["instanceId"],
                INSTANCES[from]
            );
        }
    }
}

fn id(at: usize) -> InstanceId {
    InstanceId::parse(INSTANCES[at]).unwrap()
}

proptest! {
    #[test]
    fn broadcasts_reach_exactly_the_listening_instances(ops in proptest::collection::vec(op(), 0..MAX_OPS)) {
        let mut run = Run::new();
        for op in ops {
            run.apply(op);
        }
    }
}
