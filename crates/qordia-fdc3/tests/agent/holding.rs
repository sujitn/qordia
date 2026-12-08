//! Broadcasts held for the interceptors: delivered or refused on release, with what the same
//! instance sent meanwhile answered after, in order.

use core::time::Duration;

use proptest::prelude::*;
use qordia_core::{InstanceId, Limit};
use qordia_fdc3::{Held, Input, Outbox, Rejection, Ticket};
use serde_json::{Value, json};

use crate::support::{Desk, NOW, Sent, instrument, kinds, request, sent};

const CHANNEL: &str = "fdc3.channel.1";

/// A blotter, `b1`, and a chart, `c1`, on [`CHANNEL`], the chart listening for instruments,
/// with broadcasts held.
fn desk() -> (Desk, InstanceId, InstanceId) {
    let mut desk = Desk::new();
    let (blotter, chart) = desk.blotter_and_chart();
    for instance in [&blotter, &chart] {
        let payload = json!({ "channelId": CHANNEL });
        desk.post(instance, "joinUserChannelRequest", &payload);
    }
    let payload = json!({ "channelId": null, "contextType": "fdc3.instrument" });
    desk.post(&chart, "addContextListenerRequest", &payload);
    desk.agent.hold_broadcasts(true);
    (desk, blotter, chart)
}

fn broadcast_json(ticker: &str) -> Value {
    let payload = json!({ "channelId": CHANNEL, "context": instrument(ticker) });
    request("broadcastRequest", &payload)
}

/// Has `from` broadcast an instrument, which the agent holds, and returns the hold.
fn broadcast(desk: &mut Desk, from: &InstanceId, ticker: &str) -> Held {
    let outbox = desk
        .send(from, &broadcast_json(ticker).to_string())
        .unwrap();
    assert_eq!(sent(&outbox), [], "a held broadcast is not answered yet");
    let [held] = outbox.holds() else {
        panic!("one broadcast is held");
    };
    held.clone()
}

fn release(desk: &mut Desk, ticket: Ticket, deliver: bool) -> Outbox {
    desk.handle(Input::Release { ticket, deliver }).unwrap()
}

/// The context `from` gets for the channel now.
fn current(desk: &mut Desk, from: &InstanceId) -> Value {
    let payload = json!({ "channelId": CHANNEL, "contextType": null });
    desk.answer(from, "getCurrentContextRequest", &payload)["context"].clone()
}

#[test]
fn a_released_broadcast_is_delivered_as_the_interceptors_saw_it() {
    let (mut desk, blotter, chart) = desk();
    let held = broadcast(&mut desk, &blotter, "AAPL");
    assert_eq!((held.channel.as_str(), held.arrived), (CHANNEL, NOW));
    assert_eq!(held.metadata.source.instance_id.as_deref(), Some("b1"));
    let delivered = sent(&release(&mut desk, held.ticket, true));
    let expected = [("c1", "broadcastEvent"), ("b1", "broadcastResponse")];
    assert_eq!(kinds(&delivered), expected);
    let event = &delivered[0].1["payload"];
    assert_eq!(
        event["context"],
        serde_json::to_value(&held.context).unwrap()
    );
    assert_eq!(
        event["metadata"],
        serde_json::to_value(&held.metadata).unwrap()
    );
    assert_eq!(delivered[1].1["payload"], json!({}));
    assert_eq!(current(&mut desk, &chart), instrument("AAPL"));
}

#[test]
fn a_refused_broadcast_reaches_nobody_and_never_becomes_current() {
    let (mut desk, blotter, chart) = desk();
    let held = broadcast(&mut desk, &blotter, "AAPL");
    let refused = sent(&release(&mut desk, held.ticket, false));
    assert_eq!(kinds(&refused), [("b1", "broadcastResponse")]);
    assert_eq!(refused[0].1["payload"]["error"], "AccessDenied");
    assert_eq!(current(&mut desk, &chart), Value::Null);
    let again = sent(&release(&mut desk, held.ticket, true));
    assert_eq!(again, [], "a ticket is released once");
}

#[test]
fn what_an_instance_sends_meanwhile_waits_behind_its_broadcast() {
    let (mut desk, blotter, chart) = desk();
    let first = broadcast(&mut desk, &blotter, "AAPL");
    let ask = json!({ "channelId": CHANNEL, "contextType": null });
    let asked = request("getCurrentContextRequest", &ask).to_string();
    for json in [asked, broadcast_json("MSFT").to_string()] {
        let input = Input::Message {
            from: &blotter,
            json: &json,
        };
        let queued = desk.handle_at(Duration::from_secs(1), input).unwrap();
        assert_eq!((sent(&queued), queued.holds()), (vec![], &[][..]));
    }
    assert_eq!(
        current(&mut desk, &chart),
        Value::Null,
        "others are not held"
    );
    let input = Input::Release {
        ticket: first.ticket,
        deliver: true,
    };
    let released = desk.handle_at(Duration::from_secs(2), input).unwrap();
    let delivered = sent(&released);
    let expected = [
        ("c1", "broadcastEvent"),
        ("b1", "broadcastResponse"),
        ("b1", "getCurrentContextResponse"),
    ];
    assert_eq!(kinds(&delivered), expected);
    assert_eq!(delivered[2].1["payload"]["context"], instrument("AAPL"));
    let [second] = released.holds() else {
        panic!("the second broadcast is held: {:?}", released.holds());
    };
    assert_eq!(second.arrived, NOW.saturating_add(Duration::from_secs(1)));
    assert_eq!(second.context.0, instrument("MSFT"));
}

#[test]
fn an_instance_can_queue_only_so_much_behind_a_broadcast() {
    let (mut desk, blotter, _) = desk();
    broadcast(&mut desk, &blotter, "AAPL");
    for _ in 0..Limit::MessagesBehindBroadcast.max() {
        desk.send(&blotter, &broadcast_json("MSFT").to_string())
            .unwrap();
    }
    let refused = desk.send(&blotter, &broadcast_json("MSFT").to_string());
    assert!(matches!(refused, Err(Rejection::Limit(_))), "{refused:?}");
}

#[test]
fn a_hold_ends_with_its_page() {
    let (mut desk, blotter, chart) = desk();
    let held = broadcast(&mut desk, &blotter, "AAPL");
    desk.connect("b1", "blotter");
    assert_eq!(sent(&release(&mut desk, held.ticket, true)), []);
    let gone = broadcast(&mut desk, &blotter, "MSFT");
    desk.close(&blotter);
    assert_eq!(sent(&release(&mut desk, gone.ticket, true)), []);
    assert_eq!(current(&mut desk, &chart), Value::Null);
}

#[test]
fn only_broadcasts_sent_while_holding_are_held() {
    let (mut desk, blotter, chart) = desk();
    let held = broadcast(&mut desk, &blotter, "AAPL");
    desk.agent.hold_broadcasts(false);
    let outbox = desk
        .send(&chart, &broadcast_json("MSFT").to_string())
        .unwrap();
    assert_eq!(outbox.holds(), []);
    assert_eq!(kinds(&sent(&outbox)), [("c1", "broadcastResponse")]);
    let delivered = sent(&release(&mut desk, held.ticket, true));
    assert_eq!(kinds(&delivered)[0], ("c1", "broadcastEvent"));
}

#[test]
fn a_broadcast_that_cannot_be_sent_is_answered_at_once() {
    let (mut desk, blotter, _) = desk();
    let payload = json!({ "channelId": "nowhere", "context": instrument("AAPL") });
    let json = request("broadcastRequest", &payload).to_string();
    let outbox = desk.send(&blotter, &json).unwrap();
    assert_eq!(outbox.holds(), []);
    let answered = sent(&outbox);
    assert_eq!(answered[0].1["payload"]["error"], "NoChannelFound");
}

#[test]
fn the_users_pick_of_channel_comes_after_what_the_instance_asked_before() {
    let (mut desk, blotter, _) = desk();
    let held = broadcast(&mut desk, &blotter, "AAPL");
    let payload = json!({ "channelId": "fdc3.channel.2" });
    let join = request("joinUserChannelRequest", &payload).to_string();
    assert_eq!(sent(&desk.send(&blotter, &join).unwrap()), []);
    let picked = desk.set_user_channel(&blotter, Some("fdc3.channel.3"));
    assert_eq!(picked.unwrap(), []);
    let released = release(&mut desk, held.ticket, true);
    assert_eq!(released.channels_changed(), core::slice::from_ref(&blotter));
    let released = sent(&released);
    let expected = [
        ("c1", "broadcastEvent"),
        ("b1", "broadcastResponse"),
        ("b1", "channelChangedEvent"),
        ("b1", "joinUserChannelResponse"),
        ("b1", "channelChangedEvent"),
    ];
    assert_eq!(kinds(&released), expected);
    assert_eq!(desk.agent.user_channel(&blotter), Some("fdc3.channel.3"));
}

#[test]
fn a_broadcast_whose_release_never_comes_is_delivered_in_time() {
    let (mut desk, blotter, chart) = desk();
    let held = broadcast(&mut desk, &blotter, "AAPL");
    assert_eq!(desk.tick(Duration::from_millis(4_999)), []);
    let payload = json!({ "channelId": CHANNEL, "contextType": null });
    let json = request("getCurrentContextRequest", &payload).to_string();
    let read = Input::Message {
        from: &chart,
        json: &json,
    };
    let read = desk.handle_at(Duration::from_secs(5), read).unwrap();
    let expected = [("c1", "getCurrentContextResponse")];
    assert_eq!(
        kinds(&sent(&read)),
        expected,
        "only time passing delivers it"
    );
    let delivered = desk.tick(Duration::from_secs(5));
    let expected = [("c1", "broadcastEvent"), ("b1", "broadcastResponse")];
    assert_eq!(kinds(&delivered), expected);
    assert_eq!(sent(&release(&mut desk, held.ticket, false)), []);
}

/// What a test does next: an instance sends a request (a broadcast or not), or a held
/// broadcast is released.
#[derive(Clone, Debug)]
enum Step {
    Send { blotter: bool, broadcast: bool },
    Release { which: usize, deliver: bool },
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let send = (any::<bool>(), any::<bool>())
        .prop_map(|(blotter, broadcast)| Step::Send { blotter, broadcast });
    let release =
        (0..4_usize, any::<bool>()).prop_map(|(which, deliver)| Step::Release { which, deliver });
    // Fewer steps than an instance may queue behind a broadcast.
    proptest::collection::vec(
        prop_oneof![send, release],
        0..Limit::MessagesBehindBroadcast.max(),
    )
}

/// The request UUIDs of the responses to `instance` in `sent`, in order.
fn answered<'a>(sent: &'a [Sent], instance: &str) -> impl Iterator<Item = String> + 'a {
    let instance = instance.to_owned();
    sent.iter()
        .filter(move |(to, message)| *to == instance && message["meta"]["responseUuid"].is_string())
        .map(|(_, message)| message["meta"]["requestUuid"].as_str().unwrap().to_owned())
}

proptest! {
    /// However requests and releases interleave, each instance is answered in the order it
    /// asked, once all its broadcasts are released.
    #[test]
    fn each_instance_is_answered_in_the_order_it_asked(steps in steps()) {
        let (mut desk, blotter, chart) = desk();
        let mut asked: [Vec<String>; 2] = [Vec::new(), Vec::new()];
        let mut held: Vec<Ticket> = Vec::new();
        let mut log: Vec<Sent> = Vec::new();
        let mut take = |outbox: &Outbox, held: &mut Vec<Ticket>| {
            log.extend(sent(outbox));
            held.extend(outbox.holds().iter().map(|h| h.ticket));
        };
        for (n, step) in steps.into_iter().enumerate() {
            match step {
                Step::Send { blotter: is_blotter, broadcast } => {
                    let (from, who) = if is_blotter { (&blotter, 0) } else { (&chart, 1) };
                    let mut message = if broadcast {
                        broadcast_json("AAPL")
                    } else {
                        request("getCurrentChannelRequest", &json!({}))
                    };
                    message["meta"]["requestUuid"] = json!(format!("r{n}"));
                    let outbox = desk.send(from, &message.to_string()).unwrap();
                    asked[who].push(format!("r{n}"));
                    take(&outbox, &mut held);
                }
                Step::Release { which, deliver } if !held.is_empty() => {
                    let ticket = held.remove(which % held.len());
                    take(&release(&mut desk, ticket, deliver), &mut held);
                }
                Step::Release { .. } => {}
            }
        }
        // Each release may hold another broadcast, so release until nothing is held.
        for _ in 0..64 {
            let Some(ticket) = held.pop() else { break };
            take(&release(&mut desk, ticket, true), &mut held);
        }
        prop_assert!(held.is_empty());
        let [by_blotter, by_chart] = asked;
        prop_assert_eq!(answered(&log, "b1").collect::<Vec<_>>(), by_blotter);
        prop_assert_eq!(answered(&log, "c1").collect::<Vec<_>>(), by_chart);
    }
}
