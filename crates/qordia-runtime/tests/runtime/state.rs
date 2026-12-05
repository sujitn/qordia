//! State that apps keep: who may use which, and who hears that it changed.

use core::time::Duration;

use qordia_permissions::Command;
use qordia_types::ErrorCode;
use serde_json::{Value, json};

use crate::support::{desk, sign_in, signed_in};

#[test]
fn an_app_keeps_state_of_its_own() {
    let desk = desk();
    let (chart, other) = (desk.open("chart"), desk.open("chart"));
    let blotter = desk.open("blotter");
    let key = json!({ "key": "zoom" });
    assert_eq!(desk.call(&chart, Command::GetState, &key).ok(), Value::Null);
    desk.events.take();
    let set = json!({ "key": "zoom", "value": { "level": 2 } });
    desk.call(&chart, Command::SetState, &set).ok();
    let event = json!({
        "type": "state.changed", "scope": "app", "key": "zoom", "value": { "level": 2 },
    });
    let mut hearing = vec![chart.clone(), other.clone()];
    hearing.sort();
    assert_eq!(desk.events.take(), [(event, hearing.clone())]);
    let zoom = |instance| desk.call(instance, Command::GetState, &key).ok();
    assert_eq!(zoom(&other), json!({ "level": 2 }));
    assert_eq!(zoom(&blotter), Value::Null);
    desk.call(&other, Command::DeleteState, &key).ok();
    assert_eq!(zoom(&chart), Value::Null);
    let event = json!({ "type": "state.changed", "scope": "app", "key": "zoom" });
    assert_eq!(desk.events.take(), [(event, hearing)]);
}

#[test]
fn apps_share_state_with_permission() {
    let desk = desk();
    let (blotter, chart) = (desk.open("blotter"), desk.open("chart"));
    let dock = desk.open("dock");
    desk.events.take();
    for scope in ["user", "machine"] {
        let set = json!({ "scope": scope, "key": "theme", "value": "dark" });
        desk.call(&chart, Command::SetState, &set).ok();
        let (_, hearing) = desk.events.take().remove(0);
        assert!(hearing.contains(&chart) && hearing.contains(&dock));
        assert!(!hearing.contains(&blotter));
        let theme = |from| desk.call(from, Command::GetState, &set);
        assert_eq!(theme(&dock).ok(), "dark");
        assert_eq!(theme(&blotter).error().0, ErrorCode::PermissionDenied);
    }
    let set = json!({ "scope": "team", "key": "theme", "value": "dark" });
    let denied = desk.call(&chart, Command::SetState, &set).error();
    assert_eq!(denied.0, ErrorCode::PermissionDenied);
    assert_eq!(desk.event_types(), [] as [Value; 0]);
}

#[test]
fn an_app_saves_its_work_before_it_closes() {
    let desk = signed_in();
    let chart = desk.open("chart");
    desk.runtime.sign_out();
    let draft = json!({ "key": "draft", "value": "buy" });
    desk.call(&chart, Command::SetState, &draft).ok();
    // Someone else signs in before the window has closed.
    desk.user.set("bob");
    sign_in(&desk);
    let late = json!({ "key": "draft", "value": "sell" });
    desk.call(&chart, Command::SetState, &late).ok();
    let read = |from| desk.call(from, Command::GetState, &draft).ok();
    assert_eq!(read(&chart), "sell");
    desk.wait(Duration::from_secs(5));
    assert_eq!(read(&desk.open("chart")), Value::Null);
}
