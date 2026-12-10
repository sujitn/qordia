//! What apps learn about the contexts they get: who sent them and when, from the agent, and what
//! the sender said about them, untouched.

use proptest::option;
use proptest::prelude::*;
use qordia_core::{InstanceId, Limit};
use serde_json::{Value, json};

use qordia_fdc3::request_type;

use crate::support::{Desk, NOW, instrument, request, sent};

/// The fields of the metadata that come from the app.
const SAID: [&str; 4] = ["traceId", "signature", "antiReplay", "custom"];

/// A blotter, and a chart that listens for everything the tests send it.
struct Pair {
    desk: Desk,
    blotter: InstanceId,
    chart: InstanceId,
}

impl Pair {
    fn new() -> Self {
        let mut desk = Desk::new();
        let (blotter, chart) = desk.blotter_and_chart();
        let on_channel = json!({ "channelId": "fdc3.channel.1", "contextType": null });
        desk.ask(&chart, "addContextListenerRequest", &on_channel);
        let intent = json!({ "intent": "ViewAnalysis" });
        desk.ask(&chart, "addIntentListenerRequest", &intent);
        Self {
            desk,
            blotter,
            chart,
        }
    }

    /// Sends the chart an instrument in every way there is, saying `said` about it. Returns the
    /// metadata the chart got with each.
    fn deliveries(&mut self, said: &Value) -> Vec<Value> {
        let (context, chart) = (instrument("AAPL"), json!({ "appId": "chart" }));
        let at = json!({ "appId": "chart", "instanceId": "c1" });
        let broadcast =
            json!({ "channelId": "fdc3.channel.1", "context": context, "metadata": said });
        let raise = json!({ "intent": "ViewAnalysis", "context": context, "app": at,
            "metadata": said });
        let for_context = json!({ "context": context, "app": at, "metadata": said });
        let mut got = Vec::new();
        for (kind, payload) in [
            ("broadcastRequest", broadcast),
            ("raiseIntentRequest", raise),
            ("raiseIntentForContextRequest", for_context),
        ] {
            let sent = self.desk.post(&self.blotter, kind, &payload);
            got.push(sent[0].1["payload"]["metadata"].clone());
        }
        let current = json!({ "channelId": "fdc3.channel.1", "contextType": null });
        let current = self
            .desk
            .answer(&self.chart, "getCurrentContextRequest", &current);
        got.push(current["metadata"].clone());

        let open = json!({ "app": chart, "context": context, "metadata": said });
        let (_, launch) = self.desk.open(&self.blotter, &open);
        let launch = launch.unwrap();
        self.desk.start(&launch);
        let any = json!({ "channelId": null, "contextType": null });
        let sent = self
            .desk
            .post(&launch.instance, "addContextListenerRequest", &any);
        got.push(sent[2].1["payload"]["metadata"].clone());
        got
    }

    /// Has the chart answer an intent of the blotter's with `result`, saying `said` about it.
    /// Returns the metadata the blotter got with it.
    fn result(&mut self, result: &Value, said: &Value) -> Value {
        let (desk, intent) = (&mut self.desk, Some("ViewAnalysis"));
        let (raised, _) = desk.raise(&self.blotter, intent, &instrument("AAPL"), &Value::Null);
        let paid = desk.give_result_saying(&self.chart, &raised[0].1, result, said);
        paid[0].1["payload"]["resultMetadata"].clone()
    }
}

fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        proptest::num::f64::NORMAL.prop_map(Value::from),
        ".{0,8}".prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 16, 4, |inner| {
        let fields = proptest::collection::btree_map(".{0,4}", inner.clone(), 0..4);
        prop_oneof![
            proptest::collection::vec(inner, 0..4).prop_map(Value::from),
            fields.prop_map(|fields| Value::Object(fields.into_iter().collect())),
        ]
    })
}

proptest! {
    #[test]
    fn what_an_app_says_arrives_unchanged(
        trace_id in option::of(".{0,8}"),
        others in proptest::array::uniform3(option::of(any_json())),
    ) {
        let [signature, anti_replay, custom] = others;
        let values = [trace_id.map(Value::from), signature, anti_replay, custom];
        let given = SAID.into_iter().zip(values);
        let said: Value = given.filter_map(|(field, value)| Some((field, value?))).collect();
        let mut pair = Pair::new();
        let mut got = pair.deliveries(&said);
        got.push(pair.result(&json!({ "context": instrument("A") }), &said));
        for metadata in got {
            prop_assert!(metadata["traceId"].is_string());
            for field in SAID {
                let made_up = field == "traceId" && said.get(field).is_none();
                prop_assert!(made_up || metadata.get(field) == said.get(field), "{field}: {metadata}");
            }
        }
    }
}

#[test]
fn an_app_cannot_pass_itself_off_as_another() {
    let mut pair = Pair::new();
    let source = json!({ "appId": "heatmap", "instanceId": "h1" });
    let said = json!({ "source": source, "timestamp": "1999-01-01T00:00:00.000Z", "extra": 1 });
    let expected = json!({ "appId": "blotter", "instanceId": "b1" });
    for metadata in pair.deliveries(&said) {
        assert_eq!(metadata["source"], expected);
        assert_eq!(metadata["timestamp"], NOW.to_iso8601());
        assert_eq!(metadata.get("extra"), None);
    }

    let payload = json!({ "channelId": "fdc3.channel.1", "context": instrument("A") });
    let mut spoofed = request("broadcastRequest", &payload);
    spoofed["meta"]["source"] = source;
    let outbox = pair.desk.send(&pair.blotter, &spoofed.to_string()).unwrap();
    assert_eq!(
        sent(&outbox)[0].1["payload"]["metadata"]["source"],
        expected
    );
}

#[test]
fn every_result_says_who_gave_it() {
    let mut pair = Pair::new();
    let channel = json!({ "channel": { "id": "fdc3.channel.1", "type": "user" } });
    for result in [json!({}), channel, json!({ "context": instrument("A") })] {
        let metadata = pair.result(&result, &Value::Null);
        let source = json!({ "appId": "chart", "instanceId": "c1" });
        assert_eq!(metadata["source"], source, "{result}");
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "sends 1 MiB contexts, slow under Miri; the test step runs it"
)]
fn a_context_and_what_is_said_of_it_share_a_cap() {
    let mut pair = Pair::new();
    let mut error = |padding: usize| {
        // `{"type":"t"}` and `{"custom":""}` are 25 bytes around the padding.
        let custom = json!({ "custom": "x".repeat(padding) });
        let payload = json!({ "channelId": "fdc3.channel.1", "context": { "type": "t" },
            "metadata": custom });
        let sent = pair.desk.post(&pair.blotter, "broadcastRequest", &payload);
        sent.last().unwrap().1["payload"]["error"].clone()
    };
    let room = Limit::ContextPayloadBytes.max() - 25;
    assert_eq!(error(room), Value::Null);
    assert_eq!(error(room + 1), "MalformedContext");
}

#[test]
fn a_trace_follows_each_context_to_the_instance_that_gets_it() {
    let mut pair = Pair::new();
    let trace = "5b8efff7-9803-8103-d269-b633813fc60c";
    let said = json!({ "traceId": trace });
    let at = json!({ "appId": "chart", "instanceId": pair.chart.as_str() });
    let broadcast = json!({ "channelId": "fdc3.channel.1", "context": instrument("AAPL"),
        "metadata": said });
    let raise = json!({ "intent": "ViewAnalysis", "context": instrument("AAPL"), "app": at });
    for (kind, payload, channel, intent) in [
        ("broadcastRequest", broadcast, Some("fdc3.channel.1"), None),
        ("raiseIntentRequest", raise, None, Some("ViewAnalysis")),
    ] {
        let json = request(kind, &payload).to_string();
        assert_eq!(request_type(&json).as_deref(), Some(kind));
        let outbox = pair.desk.send(&pair.blotter, &json).unwrap();
        let delivered: Vec<_> = outbox.delivered().collect();
        assert_eq!(
            outbox.trace(),
            Some(delivered[0].metadata.trace_id.as_str())
        );
        assert_eq!(delivered.len(), 1, "{kind}");
        let delivered = delivered[0];
        assert_eq!(delivered.to, &pair.chart);
        assert_eq!(delivered.context_type, "fdc3.instrument");
        assert_eq!((delivered.channel, delivered.intent), (channel, intent));
        let source = delivered.metadata.source.instance_id.as_deref();
        assert_eq!(source, Some(pair.blotter.as_str()), "{kind}");
        let traced = delivered.metadata.trace_id.as_str();
        if intent.is_none() {
            assert_eq!(traced, trace, "as the app said");
        } else {
            assert_ne!(traced, trace, "a trace of its own, as the app said none");
        }
    }
    let heartbeat = request("heartbeatAcknowledgementRequest", &json!({})).to_string();
    assert_eq!(request_type(&heartbeat), None);
    let info = request("getInfoRequest", &json!({})).to_string();
    assert_eq!(pair.desk.send(&pair.blotter, &info).unwrap().trace(), None);
}
