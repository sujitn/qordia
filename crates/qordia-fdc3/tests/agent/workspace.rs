//! Saving what the channels hold and who is on them, and restoring it into a new agent.

use qordia_core::InstanceId;
use qordia_types::workspace_v1::{SavedChannel, SavedWindow};
use serde_json::{Value, json};

use crate::support::{Desk, INSTRUMENT, instrument, metadata};

fn window(app: &str, instance: &str, channel: Option<&str>) -> SavedWindow {
    let window = json!({
        "appId": app, "instanceId": instance, "channel": channel,
        "monitor": { "x": 0, "y": 0, "width": 1920, "height": 1080, "dpi": 96 },
        "bounds": { "x": 0, "y": 0, "width": 800, "height": 600 },
    });
    serde_json::from_value(window).unwrap()
}

pub(crate) fn broadcast(desk: &mut Desk, from: &InstanceId, channel: &str, context: &Value) {
    let payload = json!({ "channelId": channel, "context": context });
    desk.post(from, "broadcastRequest", &payload);
}

fn current(desk: &mut Desk, from: &InstanceId, channel: &str, context_type: Option<&str>) -> Value {
    let payload = json!({ "channelId": channel, "contextType": context_type });
    desk.answer(from, "getCurrentContextRequest", &payload)
}

#[test]
fn channels_come_back_as_they_were() {
    let mut desk = Desk::new();
    let (blotter, chart) = (desk.connect("b1", "blotter"), desk.connect("c1", "chart"));
    desk.answer(
        &blotter,
        "getOrCreateChannelRequest",
        &json!({ "channelId": "trades" }),
    );
    broadcast(&mut desk, &blotter, "fdc3.channel.1", &instrument("IBM"));
    broadcast(&mut desk, &chart, "fdc3.channel.1", &json!({ "type": "t" }));
    broadcast(&mut desk, &chart, "trades", &instrument("AAPL"));
    broadcast(&mut desk, &chart, "fdc3.channel.2", &instrument("MSFT"));
    let clear = json!({ "channelId": "fdc3.channel.2", "contextType": null });
    desk.post(&chart, "clearContextRequest", &clear);
    let saved = desk.agent.saved_channels();
    let ids: Vec<&str> = saved.iter().map(|channel| channel.id.as_str()).collect();
    assert_eq!(ids, ["fdc3.channel.1", "trades"]);

    let mut next = Desk::new();
    let was = next.connect("x", "chart");
    broadcast(&mut next, &was, "fdc3.channel.2", &instrument("GONE"));
    let blotter = InstanceId::parse("b2").unwrap();
    // The chart's window is not in the workspace.
    let windows = [(window("blotter", "b1", None), blotter.clone())];
    next.agent.restore(saved.clone(), &windows);
    let all = next.agent.saved_channels();
    assert_eq!(all.len(), 2);
    let blotter = next.connect("b2", "blotter");
    let latest = current(&mut next, &blotter, "fdc3.channel.1", None);
    assert_eq!(latest["context"]["type"], "t");
    assert_eq!(latest["metadata"]["source"], json!({ "appId": "chart" }));
    let ibm = current(&mut next, &blotter, "fdc3.channel.1", Some(INSTRUMENT));
    assert_eq!(ibm["context"], instrument("IBM"));
    assert_eq!(ibm["metadata"], metadata("blotter", "b2", &ibm));
    let gone = current(&mut next, &blotter, "fdc3.channel.2", None);
    assert_eq!(gone["context"], Value::Null);
}

#[test]
fn a_restored_window_starts_on_its_channel() {
    let mut desk = Desk::new();
    let ids = ["b1", "c1", "h1"].map(|id| InstanceId::parse(id).unwrap());
    let [blotter, chart, heatmap] = &ids;
    let windows = [
        (
            window("blotter", "b0", Some("fdc3.channel.3")),
            blotter.clone(),
        ),
        (
            window("chart", "c0", Some("no such channel")),
            chart.clone(),
        ),
        (
            window("heatmap", "h0", Some("fdc3.channel.4")),
            heatmap.clone(),
        ),
    ];
    desk.agent.restore(Vec::new(), &windows);
    assert_eq!(desk.agent.user_channel(blotter), Some("fdc3.channel.3"));
    assert_eq!(desk.agent.user_channel(chart), None);
    let on = |desk: &mut Desk, from| desk.answer(from, "getCurrentChannelRequest", &json!({}));
    // It loads twice, such as when it first sends its user to sign in.
    for _ in 0..2 {
        desk.connect("b1", "blotter");
        assert_eq!(on(&mut desk, blotter)["channel"]["id"], "fdc3.channel.3");
    }
    desk.post(blotter, "leaveCurrentChannelRequest", &json!({}));
    desk.connect("b1", "blotter");
    assert_eq!(on(&mut desk, blotter)["channel"], Value::Null);
    assert_eq!(desk.agent.user_channel(blotter), None);
    desk.close(heatmap);
    assert_eq!(desk.agent.user_channel(heatmap), None);
}

#[test]
fn what_no_app_could_have_sent_stays_away() {
    let mut desk = Desk::new();
    let chart = desk.connect("c1", "chart");
    broadcast(&mut desk, &chart, "fdc3.channel.1", &instrument("IBM"));
    let good = desk.agent.saved_channels().remove(0).contexts.remove(0);
    let mut untyped = good.clone();
    untyped.context.remove("type");
    let mut unsigned = good.clone();
    unsigned.metadata.remove("source");
    let private = desk.answer(&chart, "createPrivateChannelRequest", &json!({}));
    let private = private["privateChannel"]["id"].as_str().unwrap();
    let channel = |id: &str, contexts| SavedChannel {
        id: id.to_owned(),
        contexts,
    };
    let saved = vec![
        channel("fdc3.channel.1", vec![untyped, unsigned, good.clone()]),
        channel("", vec![good.clone()]),
        channel(private, vec![good.clone()]),
    ];
    desk.agent.restore(saved, &[]);
    let [left] = <[SavedChannel; 1]>::try_from(desk.agent.saved_channels()).unwrap();
    assert_eq!(
        (left.id.as_str(), left.contexts.len()),
        ("fdc3.channel.1", 1)
    );
    let payload = json!({ "channelId": private, "contextType": null });
    let kept = desk.answer(&chart, "getCurrentContextRequest", &payload);
    assert_eq!(kept["context"], Value::Null);
}
