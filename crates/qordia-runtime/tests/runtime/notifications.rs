//! Notifications: the first module granted `notifications.manage` shows them once its page
//! listens, and the operating system shows those it cannot.

use core::time::Duration;

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_types::ErrorCode;
use qordia_windows::HostEvent;
use serde_json::{Value, json};

use crate::choosing::{heard_by, listen_with, started, window};
use crate::support::{Answered, Desk, signed_in};

/// A module that shows the desk's notifications, and adds a button to those about instruments.
fn center(id: &str) -> Value {
    let chart = json!({"id": format!("{id}.chart"), "title": "Chart it", "intent": "ViewChart",
        "contexts": ["fdc3.instrument"]});
    json!({"id": id, "version": "1.0.0", "engine": "*", "title": "Notifications",
        "main": "index.js", "permissions": ["notifications.manage"],
        "contributes": {"notificationActions": [chart]}})
}

fn create(desk: &Desk, from: &InstanceId, notification: &Value) -> Answered {
    let args = json!({ "notification": notification });
    desk.call(from, Command::CreateNotification, &args)
}

fn listen(desk: &Desk, center: &InstanceId, listening: bool) -> Answered {
    listen_with(desk, center, Command::ListenNotifications, listening)
}

/// The notifications `center` was given since the last look.
fn given(desk: &Desk, center: &InstanceId) -> Vec<Value> {
    let given = heard_by(desk, center).into_iter();
    given.map(|event| event["notification"].clone()).collect()
}

/// The titles of the notifications the operating system showed since the last look.
fn on_system(desk: &Desk) -> Vec<String> {
    let shown = desk.notifier.take().into_iter();
    shown.map(|(title, _)| title).collect()
}

/// A started desk whose notification center module listens: its window and the blotter's.
fn listening() -> (Desk, InstanceId, InstanceId) {
    let (desk, opened) = started(&[center("acme.center")]);
    let center = window(&opened, "acme.center");
    assert!(listen(&desk, &center, true).ok().is_null());
    (desk, center, window(&opened, "blotter"))
}

#[test]
fn the_center_gets_each_notification_with_its_buttons_and_metadata_unchanged() {
    let (desk, center, blotter) = listening();
    let metadata = json!({ "traceId": "t-1", "custom": { "desk": "rates" } });
    let instrument = json!({ "type": "fdc3.instrument", "id": { "ticker": "AAPL" } });
    let ticket =
        json!({ "title": "Ticket", "intent": "StartTrade", "app": { "appId": "blotter" } });
    let request = json!({ "title": "Filled", "body": "100 AAPL", "context": instrument,
        "actions": [ticket], "metadata": metadata });
    assert_eq!(create(&desk, &blotter, &request).ok(), "1");
    let chart = json!({ "title": "Chart it", "intent": "ViewChart" });
    let notification = json!({ "id": "1", "app": { "appId": "blotter", "title": "Blotter" },
        "title": "Filled", "body": "100 AAPL", "context": instrument, "actions": [ticket, chart],
        "metadata": metadata });
    assert_eq!(given(&desk, &center), [notification]);
    assert_eq!(on_system(&desk), Vec::<String>::new());
}

#[test]
fn without_a_center_the_system_shows_each_notification_without_its_buttons() {
    let (desk, opened) = started(&[]);
    let blotter = window(&opened, "blotter");
    let buttons = [json!({ "title": "Ticket", "intent": "StartTrade" })];
    let filled = json!({ "title": "Filled", "body": "100 AAPL", "actions": buttons });
    assert_eq!(create(&desk, &blotter, &filled).ok(), "1");
    create(&desk, &blotter, &json!({ "title": "Rejected" })).ok();
    let shown = [
        ("Blotter: Filled".to_owned(), "100 AAPL".to_owned()),
        ("Blotter: Rejected".to_owned(), String::new()),
    ];
    assert_eq!(desk.notifier.take(), shown);
}

#[test]
fn the_system_shows_five_notifications_in_ten_seconds_at_most() {
    let (desk, opened) = started(&[]);
    let blotter = window(&opened, "blotter");
    for n in 1..=6 {
        create(&desk, &blotter, &json!({ "title": format!("n{n}") })).ok();
    }
    assert_eq!(on_system(&desk).len(), 5);
    desk.wait(Duration::from_secs(10));
    create(&desk, &blotter, &json!({ "title": "n7" })).ok();
    assert_eq!(on_system(&desk), ["Blotter: n7"]);
}

#[test]
fn while_the_desk_is_locked_the_system_shows_only_who_sent_a_notification() {
    let desk = signed_in();
    let blotter = desk.open("blotter");
    desk.idle();
    let filled = json!({ "title": "Filled 5,000 AAPL", "body": "at 189.20" });
    create(&desk, &blotter, &filled).ok();
    let shown = ("Blotter".to_owned(), "New notification".to_owned());
    assert_eq!(desk.notifier.take(), [shown]);
}

#[test]
fn once_the_centers_window_has_gone_the_system_shows_notifications_at_once() {
    let (desk, opened) = started(&[center("acme.center")]);
    let (center, blotter) = (window(&opened, "acme.center"), window(&opened, "blotter"));
    desk.runtime
        .on_host_event(&HostEvent::Closed(center))
        .unwrap();
    create(&desk, &blotter, &json!({ "title": "Filled" })).ok();
    assert_eq!(on_system(&desk), ["Blotter: Filled"]);
}

#[test]
fn notifications_wait_for_the_center_and_the_system_shows_the_late_and_those_without_room() {
    let (desk, opened) = started(&[center("acme.center")]);
    let (center, blotter) = (window(&opened, "acme.center"), window(&opened, "blotter"));
    let titled = |n: u32| json!({ "title": format!("n{n}") });
    for n in 1..=17 {
        create(&desk, &blotter, &titled(n)).ok();
    }
    assert_eq!(on_system(&desk), ["Blotter: n1"]);
    desk.wait(Duration::from_secs(5));
    create(&desk, &blotter, &titled(18)).ok();
    desk.wait(Duration::from_secs(5));
    // Sixteen are late, and the system shows five of them.
    let late: Vec<String> = (2..=6).map(|n| format!("Blotter: n{n}")).collect();
    assert_eq!(on_system(&desk), late);

    listen(&desk, &center, true).ok();
    let waited: Vec<Value> = given(&desk, &center)
        .iter()
        .map(|notification| notification["title"].clone())
        .collect();
    assert_eq!(waited, ["n18"]);
}

#[test]
fn notifications_wait_again_once_the_centers_page_goes_or_stops_listening() {
    let (desk, center, blotter) = listening();
    desk.runtime.page_left(&center);
    create(&desk, &blotter, &json!({ "title": "Filled" })).ok();
    assert_eq!(given(&desk, &center), Vec::<Value>::new());
    listen(&desk, &center, true).ok();
    assert_eq!(given(&desk, &center).len(), 1);

    listen(&desk, &center, false).ok();
    create(&desk, &blotter, &json!({ "title": "Rejected" })).ok();
    assert_eq!(given(&desk, &center), Vec::<Value>::new());
    assert_eq!(on_system(&desk), Vec::<String>::new());
}

#[test]
fn only_the_first_module_granted_notifications_manage_listens() {
    let (desk, opened) = started(&[center("acme.center"), center("acme.other")]);
    let (_, message) = listen(&desk, &window(&opened, "acme.other"), true).error();
    let only =
        "only module `acme.center`, the first granted `notifications.manage`, uses it on this desk";
    assert_eq!(message, only);
    let blotter = window(&opened, "blotter");
    let args = json!({ "listening": true });
    let (_, message) = desk
        .call(&blotter, Command::ListenNotifications, &args)
        .error();
    assert_eq!(message, "`listen_notifications` is for modules, not apps");
}

#[test]
fn a_notification_has_a_title_a_typed_context_four_buttons_and_64_kib_at_most() {
    let (desk, center, blotter) = listening();
    let button = json!({ "title": "Open", "intent": "ViewChart" });
    let five = json!({ "title": "Filled", "actions": vec![button; 5] });
    assert_eq!(
        create(&desk, &blotter, &five).error().0,
        ErrorCode::LimitExceeded
    );
    let long = json!({ "title": "Filled", "body": "x".repeat(64 * 1024) });
    assert_eq!(
        create(&desk, &blotter, &long).error().0,
        ErrorCode::LimitExceeded
    );
    let untyped = json!({ "title": "Filled", "context": { "id": { "ticker": "AAPL" } } });
    assert_eq!(
        create(&desk, &blotter, &untyped).error().0,
        ErrorCode::InvalidInput
    );
    let untitled = json!({ "title": "" });
    assert_eq!(
        create(&desk, &blotter, &untitled).error().0,
        ErrorCode::InvalidInput
    );
    assert_eq!(given(&desk, &center), Vec::<Value>::new());
}

#[test]
fn the_modules_left_out_are_named_in_one_system_notification() {
    let (desk, _) = started(&[]);
    desk.runtime.left_out(&[]);
    assert_eq!(on_system(&desk), Vec::<String>::new());
    desk.runtime
        .left_out(&["module `acme.one`: it needs Qordia ^9".to_owned()]);
    let one = (
        "A module was left out".to_owned(),
        "module `acme.one`: it needs Qordia ^9".to_owned(),
    );
    assert_eq!(desk.notifier.take(), [one]);
    let reasons = [
        "module `acme.one`: it needs Qordia ^9".to_owned(),
        "`@acme/two` is missing".to_owned(),
    ];
    desk.runtime.left_out(&reasons);
    let both = (
        "2 modules were left out".to_owned(),
        "module `acme.one`: it needs Qordia ^9\nThe log says why the others were.".to_owned(),
    );
    assert_eq!(desk.notifier.take(), [both]);
}

/// The module window `from` has the system show `notification`.
fn show_on_system(desk: &Desk, from: &InstanceId, notification: &Value) -> Answered {
    let args = json!({ "created": notification });
    desk.call_module(from, Command::ShowOnSystem, &args)
}

#[test]
fn the_center_has_the_system_show_a_notification_it_was_given_five_in_ten_seconds() {
    let (desk, center, blotter) = listening();
    create(
        &desk,
        &blotter,
        &json!({ "title": "Filled", "body": "100 AAPL" }),
    )
    .ok();
    let [filled] = <[Value; 1]>::try_from(given(&desk, &center)).unwrap();
    assert_eq!(show_on_system(&desk, &center, &filled).ok(), true);
    let shown = ("Blotter: Filled".to_owned(), "100 AAPL".to_owned());
    assert_eq!(desk.notifier.take(), [shown]);
    for _ in 1..=4 {
        assert_eq!(show_on_system(&desk, &center, &filled).ok(), true);
    }
    assert_eq!(show_on_system(&desk, &center, &filled).ok(), false);
    assert_eq!(on_system(&desk).len(), 4);
}

#[test]
fn only_the_center_shows_a_notification_on_the_system_and_no_larger_than_64_kib() {
    let (desk, opened) = started(&[center("acme.center"), center("acme.other")]);
    let (center, blotter) = (window(&opened, "acme.center"), window(&opened, "blotter"));
    let notification = json!({ "id": "1", "app": { "appId": "blotter", "title": "Blotter" },
        "title": "Filled", "actions": [] });
    let (_, message) = show_on_system(&desk, &window(&opened, "acme.other"), &notification).error();
    assert!(
        message.starts_with("only module `acme.center`"),
        "{message}"
    );
    let args = json!({ "created": notification });
    let (_, message) = desk.call(&blotter, Command::ShowOnSystem, &args).error();
    assert_eq!(message, "`show_on_system` is for modules, not apps");
    let mut long = notification.clone();
    long["body"] = json!("x".repeat(64 * 1024));
    let (code, _) = show_on_system(&desk, &center, &long).error();
    assert_eq!(code, ErrorCode::LimitExceeded);
    let (code, _) = show_on_system(&desk, &center, &json!({ "title": "Filled" })).error();
    assert_eq!(code, ErrorCode::InvalidInput);
    assert_eq!(on_system(&desk), Vec::<String>::new());
}
