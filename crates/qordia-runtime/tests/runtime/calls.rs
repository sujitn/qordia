//! Calls from pages: what each answers and asks of the window host, and what each app may see
//! and control.

use core::time::Duration;

use proptest::prelude::*;
use qordia_core::Limit;
use qordia_permissions::Command;
use qordia_runtime::Caller;
use qordia_types::ErrorCode;
use qordia_windows::fakes::Request;
use qordia_windows::{Corner, HostError, HostEvent, Position, Size, Spot, WindowSpec};
use serde_json::{Value, json};

use crate::support::{Answered, Desk, desk};

/// Asks for a ladder from the chart, which may launch apps. Returns what the host is to open, with
/// the answer.
pub(crate) fn launch_ladder(desk: &Desk, args: &Value) -> (WindowSpec, Answered) {
    let chart = desk.open("chart");
    let answer = desk.call(&chart, Command::LaunchApp, args);
    let Some(Request::Open(spec)) = desk.host.take().pop() else {
        panic!("no window asked for")
    };
    (spec, answer)
}

pub(crate) fn ladder() -> Value {
    json!({ "appId": "ladder" })
}

#[test]
fn a_launch_answers_with_the_window_once_it_is_open() {
    let desk = desk();
    let args = json!({
        "appId": "ladder",
        "position": { "x": -400, "y": 20 },
        "size": { "width": 300, "height": 900 },
    });
    let (spec, answer) = launch_ladder(&desk, &args);
    let position = Position { x: -400, y: 20 };
    assert_eq!(spec.spot, Some(Spot::Position(position)));
    assert_eq!(spec.size, Size::new(300, 900).unwrap());
    assert!(answer.is_waiting());
    desk.opened(&spec.instance);
    // Where the host opened it, which may differ from where it was asked to.
    let window = json!({
        "instanceId": spec.instance.to_string(),
        "appId": "ladder",
        "title": "Price Ladder",
        "position": { "x": 100, "y": 80 },
        "size": { "width": 1024, "height": 768 },
        "focused": true,
        "channel": null,
    });
    assert_eq!(answer.ok(), window);
}

#[test]
fn a_launch_fails_when_its_window_does() {
    let desk = desk();
    let (WindowSpec { instance, .. }, answer) = launch_ladder(&desk, &ladder());
    let reason = HostError::Failed("no display".to_owned());
    let failed = HostEvent::OpenFailed { instance, reason };
    desk.runtime.on_host_event(&failed).unwrap();
    let (code, message) = answer.error();
    assert_eq!(code, ErrorCode::Unavailable);
    assert_eq!(message, "the window host failed: no display");

    let (WindowSpec { instance, .. }, answer) = launch_ladder(&desk, &ladder());
    let closed = HostEvent::Closed(instance);
    desk.runtime.on_host_event(&closed).unwrap();
    let early = "the window closed before it opened".to_owned();
    assert_eq!(answer.error(), (ErrorCode::Unavailable, early));
}

#[test]
fn a_call_waits_for_a_window_only_so_long() {
    let desk = desk();
    let (_, answer) = launch_ladder(&desk, &ladder());
    desk.clock.advance(Duration::from_millis(29_999));
    desk.runtime.tick();
    assert!(answer.is_waiting());
    desk.clock.advance(Duration::from_millis(1));
    desk.runtime.tick();
    assert_eq!(answer.error().0, ErrorCode::Timeout);
}

#[test]
fn calls_waiting_for_one_window_are_capped_at_the_boundary() {
    let desk = desk();
    let (WindowSpec { instance, .. }, launched) = launch_ladder(&desk, &ladder());
    let current = || desk.call(&instance, Command::CurrentWindow, &json!({}));
    let waiting: Vec<Answered> = (1..Limit::CallsPerOpeningWindow.max())
        .map(|_| current())
        .collect();
    assert_eq!(current().error().0, ErrorCode::LimitExceeded);
    desk.opened(&instance);
    for answer in waiting {
        assert_eq!(answer.ok(), launched.ok());
    }
    assert_eq!(current().ok(), launched.ok());
}

#[test]
fn an_app_controls_its_own_windows() {
    let desk = desk();
    let (me, other) = (desk.open("blotter"), desk.open("blotter"));
    desk.host.take();
    let id = other.to_string();
    let at = json!({ "instanceId": id, "position": { "x": 1, "y": 2 } });
    let size = json!({ "instanceId": id, "size": { "width": 200, "height": 150 } });
    let only = json!({ "instanceId": id });
    let calls = [
        (Command::MoveWindow, &at),
        (Command::ResizeWindow, &size),
        (Command::FocusWindow, &only),
        (Command::CloseWindow, &only),
    ];
    for (command, args) in calls {
        assert_eq!(desk.call(&me, command, args).ok(), Value::Null);
    }
    let asked = [
        Request::Move(other.clone(), Spot::Position(Position { x: 1, y: 2 })),
        Request::Resize(other.clone(), Size::MIN),
        Request::Focus(other.clone()),
        Request::Close(other),
    ];
    assert_eq!(desk.host.take(), asked);
    let refusal = HostError::NoSuchWindow(me.clone());
    desk.host.refuse_with(refusal.clone());
    let refused = desk.call(&me, Command::FocusWindow, &only);
    assert_eq!(
        refused.error(),
        (ErrorCode::Unavailable, refusal.to_string())
    );
}

#[test]
fn only_windows_manage_reaches_the_windows_of_other_apps() {
    let desk = desk();
    let (blotter, chart, dock) = (desk.open("blotter"), desk.open("chart"), desk.open("dock"));
    let seen_by = |instance| {
        let windows = desk.call(instance, Command::ListWindows, &json!({})).ok();
        let ids = windows.as_array().unwrap().iter();
        ids.map(|w| w["appId"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(seen_by(&blotter), ["blotter"]);
    assert_eq!(seen_by(&dock), ["blotter", "chart", "dock"]);

    let args = json!({ "instanceId": chart.to_string() });
    let refused = desk.call(&blotter, Command::FocusWindow, &args);
    let needs = "app `blotter` needs the `windows.manage` permission in the desk's manifest";
    assert_eq!(
        refused.error(),
        (ErrorCode::PermissionDenied, needs.to_owned())
    );
    let allowed = desk.call(&dock, Command::FocusWindow, &args);
    assert_eq!(allowed.ok(), Value::Null);
}

#[test]
fn events_reach_the_apps_that_may_control_the_window() {
    let desk = desk();
    let (blotter, dock) = (desk.open("blotter"), desk.open("dock"));
    desk.events.take();
    let second = desk.open("blotter");
    let moved = HostEvent::Moved {
        instance: second.clone(),
        corner: Corner {
            x: 5,
            y: 6,
            dpi: 96,
        },
    };
    desk.runtime.on_host_event(&moved).unwrap();
    let closed = HostEvent::Closed(second.clone());
    desk.runtime.on_host_event(&closed).unwrap();
    let events = desk.events.take();
    let heard: Vec<_> = events
        .iter()
        .map(|(event, audience)| (event["type"].as_str().unwrap(), audience.as_slice()))
        .collect();
    let all = [blotter.clone(), dock.clone(), second];
    let rest = &all[..2];
    let expected = [
        ("app.launched", &all[..]),
        ("window.moved", &all[..]),
        ("app.closed", rest),
    ];
    assert_eq!(heard, expected);
    assert_eq!(events[1].0["window"]["position"]["x"], 5);
}

#[test]
fn an_app_reads_its_own_manifest_entry() {
    let desk = desk();
    let blotter = desk.open("blotter");
    let entry = desk.call(&blotter, Command::GetManifest, &json!({})).ok();
    let expected = json!({
        "appId": "blotter",
        "title": "Blotter",
        "type": "web",
        "details": { "url": "blotter/index.html" },
        "window": { "width": 900, "height": 600 },
    });
    assert_eq!(entry, expected);
}

#[test]
fn the_sign_in_page_signs_in_and_out_and_nothing_else() {
    let desk = desk();
    let call = |command, args: &Value| desk.call_as(&Caller::SignIn, command, args);
    assert_eq!(call(Command::GetSession, &json!({})).ok(), Value::Null);
    for (command, args) in [
        (Command::ListApps, json!({})),
        (Command::LaunchApp, ladder()),
        (Command::ListWindows, json!({})),
    ] {
        let (code, message) = call(command, &args).error();
        assert_eq!(code, ErrorCode::PermissionDenied);
        let name = command.name();
        assert_eq!(message, format!("the sign-in page cannot call `{name}`"));
    }
}

#[test]
fn calls_that_make_no_sense_say_why() {
    let desk = desk();
    let chart = desk.open("chart");
    let id = chart.to_string();
    // A bar, which a module's window may be and an app's may not.
    let tiny = json!({ "instanceId": id, "size": { "width": 1280, "height": 40 } });
    let far = json!({ "instanceId": id, "position": { "x": 1i64 << 40, "y": 0 } });
    let stranger = json!({ "instanceId": "stranger" });
    let cases = [
        (Command::LaunchApp, json!({}), "missing field `appId`"),
        (
            Command::LaunchApp,
            json!({ "appId": "nope" }),
            "the manifest has no app `nope`",
        ),
        (
            Command::MoveWindow,
            json!({ "instanceId": id }),
            "missing field `position`",
        ),
        (Command::MoveWindow, far, "is too far from the desktop"),
        (
            Command::ResizeWindow,
            tiny,
            "window size 1280x40 is outside 200x150",
        ),
        (
            Command::FocusWindow,
            json!({ "instanceId": 5 }),
            "invalid type",
        ),
        (
            Command::FocusWindow,
            stranger,
            "no window is open for instance stranger",
        ),
        (
            Command::Fdc3Post,
            json!({ "message": "{}" }),
            "is not connected",
        ),
        (
            Command::WatchEvents,
            json!({}),
            "`watch_events` is not a call",
        ),
    ];
    for (command, args, why) in cases {
        let (code, message) = desk.call(&chart, command, &args).error();
        assert!(message.contains(why), "{command:?} {args}: {message}");
        assert!(matches!(
            code,
            ErrorCode::InvalidInput | ErrorCode::NotFound
        ));
    }
}

proptest! {
    /// Whatever an app without `windows.manage` calls, nothing happens to another app's
    /// window, and no answer tells of one.
    #[test]
    #[cfg_attr(miri, ignore = "reads the manifest's file; the test step runs it")]
    fn no_call_reaches_another_apps_window(
        calls in proptest::collection::vec((0..Command::ALL.len(), 0usize..4), 0..20),
    ) {
        let desk = desk();
        let chart = desk.open("chart");
        let others = [desk.open("blotter"), desk.open("ladder"), desk.open("dock")];
        desk.host.take();
        for (command, target) in calls {
            let target = others.get(target).unwrap_or(&chart);
            let args = json!({
                "instanceId": target.to_string(),
                "appId": "chart",
                "position": { "x": 0, "y": 0 },
                "size": { "width": 500, "height": 500 },
            });
            let answer = desk.call(&chart, Command::ALL[command], &args);
            for request in desk.host.take() {
                let request = format!("{request:?}");
                prop_assert!(!others.iter().any(|o| request.contains(&o.to_string())), "{request}");
            }
            if !answer.is_waiting() {
                let answer = format!("{answer:?}");
                prop_assert!(!others.iter().any(|o| answer.contains(&o.to_string())), "{answer}");
            }
        }
    }
}
