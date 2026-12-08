//! The user puts instances on user channels, as with a channel picker, and the runtime learns
//! whose channel changed.

use qordia_core::{AppId, Classify, ErrorCode, InstanceId};
use qordia_fdc3::Input;
use serde_json::json;

use crate::support::{Desk, NOBODY, kinds, request};

#[test]
fn the_user_puts_an_instance_on_a_channel_and_it_hears_of_it() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let put = desk
        .set_user_channel(&blotter, Some("fdc3.channel.3"))
        .unwrap();
    assert_eq!(kinds(&put), [("b1", "channelChangedEvent")]);
    let on_three = json!({ "currentChannelId": "fdc3.channel.3" });
    assert_eq!(put[0].1["payload"], on_three);
    assert_eq!(desk.agent.user_channel(&blotter), Some("fdc3.channel.3"));
    let taken_off = desk.set_user_channel(&blotter, None).unwrap();
    assert_eq!(
        taken_off[0].1["payload"],
        json!({ "currentChannelId": null })
    );
    let unknown = desk.set_user_channel(&blotter, Some("trades")).unwrap_err();
    assert_eq!(unknown.to_string(), "there is no user channel `trades`");
    assert_eq!(unknown.code(), ErrorCode::NotFound);
}

#[test]
fn a_window_still_loading_starts_on_the_channel_the_user_picked() {
    let mut desk = Desk::new();
    let blotter = InstanceId::parse("b1").unwrap();
    assert_eq!(desk.set_user_channel(&blotter, None).unwrap(), []);
    let picked = desk.set_user_channel(&blotter, Some("fdc3.channel.5"));
    assert_eq!(picked.unwrap(), []);
    assert_eq!(desk.agent.user_channel(&blotter), Some("fdc3.channel.5"));
    desk.connect("b1", "blotter");
    let on = desk.answer(&blotter, "getCurrentChannelRequest", &json!({}));
    assert_eq!(on["channel"]["id"], "fdc3.channel.5");
    desk.close(&blotter);
    assert_eq!(desk.agent.user_channel(&blotter), None);
}

/// The instances whose user channel changes once the agent takes `input`.
fn changed(desk: &mut Desk, input: Input<'_>) -> Vec<String> {
    let outbox = desk.handle(input).unwrap();
    outbox
        .channels_changed()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn the_runtime_learns_whose_user_channel_changed() {
    let mut desk = Desk::new();
    let blotter = desk.connect("b1", "blotter");
    let three = Some("fdc3.channel.3");
    let pick = |instance, channel| Input::SetUserChannel { instance, channel };
    assert_eq!(changed(&mut desk, pick(&blotter, three)), ["b1"]);
    assert_eq!(
        changed(&mut desk, pick(&blotter, three)),
        NOBODY,
        "it is there already"
    );
    let leave = request("leaveCurrentChannelRequest", &json!({})).to_string();
    let from = &blotter;
    assert_eq!(
        changed(&mut desk, Input::Message { from, json: &leave }),
        ["b1"]
    );
    let join = json!({ "channelId": "fdc3.channel.1" });
    let join = request("joinUserChannelRequest", &join).to_string();
    assert_eq!(
        changed(&mut desk, Input::Message { from, json: &join }),
        ["b1"]
    );
    let reload = |instance: &InstanceId, app| Input::Connected {
        instance: instance.clone(),
        app: AppId::parse(app).unwrap(),
    };
    let reloaded = changed(&mut desk, reload(&blotter, "blotter"));
    assert_eq!(reloaded, ["b1"], "a new page starts on none");

    let chart = InstanceId::parse("c1").unwrap();
    assert_eq!(changed(&mut desk, pick(&chart, None)), NOBODY);
    assert_eq!(
        changed(&mut desk, pick(&chart, three)),
        ["c1"],
        "still loading"
    );
    let connected = changed(&mut desk, reload(&chart, "chart"));
    assert_eq!(connected, NOBODY, "it starts where the user put it");
    let closed = Input::Disconnected { instance: &chart };
    assert_eq!(changed(&mut desk, closed), NOBODY);
}
