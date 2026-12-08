//! Putting app windows on user channels, as a channel picker does: the window then says which
//! channel its app is on, and those who may control it hear of each change.

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_runtime::Caller;
use qordia_types::ErrorCode;
use serde_json::{Value, json};

use crate::calls::{ladder, launch_ladder};
use crate::choosing::{signed_in_with, started, window};
use crate::support::{Answered, Desk};

/// A module granted `permissions`, which puts app windows on channels as a dock's picker does.
fn picker(id: &str, permissions: &[&str]) -> Value {
    json!({"id": id, "version": "1.0.0", "engine": "*", "title": "Picker", "main": "index.js",
        "permissions": permissions})
}

fn join(desk: &Desk, from: &Caller, target: &InstanceId, channel: &Value) -> Answered {
    let args = json!({ "instanceId": target.to_string(), "channelId": channel });
    desk.call_as(from, Command::JoinChannel, &args)
}

/// The `window.channelChanged` events since the last look, each with who heard it.
fn channel_events(desk: &Desk) -> Vec<(Value, Vec<InstanceId>)> {
    let events = desk.events.take().into_iter();
    let changed = events.filter(|(event, _)| event["type"] == "window.channelChanged");
    changed.collect()
}

/// The one `window.channelChanged` event since the last look, and who heard it.
fn channel_event(desk: &Desk) -> (Value, Vec<InstanceId>) {
    let events = channel_events(desk);
    let [event] = <[_; 1]>::try_from(events).unwrap_or_else(|all| panic!("{all:?}"));
    event
}

#[test]
fn a_picker_puts_an_app_on_a_channel_and_its_window_says_so() {
    let (desk, opened) = started(&[picker(
        "acme.picker",
        &["channels.manage", "windows.manage"],
    )]);
    let blotter = window(&opened, "blotter");
    let picker = window(&opened, "acme.picker");
    let (one, by_picker) = (json!("fdc3.channel.1"), Caller::Module(picker.clone()));
    assert!(join(&desk, &by_picker, &blotter, &one).ok().is_null());
    let (event, audience) = channel_event(&desk);
    assert_eq!(event["window"]["instanceId"], blotter.to_string());
    assert_eq!(event["window"]["channel"], one);
    assert!(audience.contains(&picker) && audience.contains(&blotter));
    let listed = desk
        .call_module(&picker, Command::ListWindows, &json!({}))
        .ok();
    let mut listed = listed.as_array().unwrap().iter();
    let shown = listed.find(|w| w["instanceId"] == blotter.to_string());
    assert_eq!(shown.unwrap()["channel"], one);

    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    join(&desk, &by_picker, &blotter, &Value::Null).ok();
    assert_eq!(channel_event(&desk).0["window"]["channel"], Value::Null);
}

#[test]
fn a_window_still_opening_says_its_channel_once_open() {
    let (desk, opened) = started(&[picker("acme.picker", &["channels.manage"])]);
    let by_picker = Caller::Module(window(&opened, "acme.picker"));
    let (ladder, answer) = launch_ladder(&desk, &ladder());
    join(
        &desk,
        &by_picker,
        &ladder.instance,
        &json!("fdc3.channel.2"),
    )
    .ok();
    assert_eq!(channel_events(&desk), []);
    desk.opened(&ladder.instance);
    assert_eq!(answer.ok()["channel"], "fdc3.channel.2");
}

#[test]
fn only_a_user_channel_an_app_window_and_the_permission_will_do() {
    let modules = [
        picker("acme.picker", &["channels.manage"]),
        picker("acme.other", &[]),
    ];
    let (desk, opened) = started(&modules);
    let blotter = window(&opened, "blotter");
    let other = window(&opened, "acme.other");
    let by_picker = Caller::Module(window(&opened, "acme.picker"));
    let one = json!("fdc3.channel.1");
    let (code, message) = join(&desk, &by_picker, &blotter, &json!("trades")).error();
    assert_eq!(code, ErrorCode::NotFound);
    assert_eq!(message, "there is no user channel `trades`");
    let module_window = join(&desk, &by_picker, &other, &one).error();
    assert_eq!(module_window.0, ErrorCode::NotFound);

    let (code, message) = join(&desk, &Caller::Module(other), &blotter, &one).error();
    assert_eq!(code, ErrorCode::PermissionDenied);
    assert!(message.contains("`channels.manage`"), "{message}");
    let by_app = join(&desk, &Caller::App(blotter.clone()), &blotter, &one);
    assert_eq!(by_app.error().0, ErrorCode::PermissionDenied);
    assert_eq!(channel_events(&desk), []);
}

#[test]
fn no_window_moves_while_the_desk_is_locked() {
    let (desk, opened) = signed_in_with(&[picker("acme.picker", &["channels.manage"])]);
    let blotter = window(&opened, "blotter");
    let by_picker = Caller::Module(window(&opened, "acme.picker"));
    let one = json!("fdc3.channel.1");
    desk.idle();
    let locked = join(&desk, &by_picker, &blotter, &one).error();
    assert_eq!(locked.0, ErrorCode::Unauthenticated);
    desk.come_back();
    assert!(join(&desk, &by_picker, &blotter, &one).ok().is_null());
}
