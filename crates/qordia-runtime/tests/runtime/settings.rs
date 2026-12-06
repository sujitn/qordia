//! Module settings: each has the user's value, else the desk's, else its default, and the module's
//! page hears when it changes.

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_types::ErrorCode;
use serde_json::{Value, json};

use crate::choosing::{heard_by, signed_in_with, started, window};
use crate::support::{Answered, Desk};

/// A module with settings: how long its toasts show, and where.
pub(crate) fn toasts() -> Value {
    json!({"id": "acme.toasts", "version": "1.0.0", "engine": "*", "title": "Toasts",
        "main": "index.js", "contributes": {"settings": {
            "seconds": {"type": "integer", "default": 5, "minimum": 1},
            "place": {"type": "string", "default": "corner", "enum": ["corner", "top"]}}}})
}

fn get(desk: &Desk, from: &InstanceId, setting: &str) -> Answered {
    desk.call_module(from, Command::GetSetting, &json!({ "setting": setting }))
}

pub(crate) fn set(desk: &Desk, from: &InstanceId, setting: &str, value: &Value) -> Answered {
    let args = json!({ "setting": setting, "value": value });
    desk.call_module(from, Command::SetSetting, &args)
}

pub(crate) fn changed(seconds: i64) -> Value {
    json!({ "type": "setting.changed", "setting": "seconds", "value": seconds })
}

#[test]
fn a_setting_has_its_default_until_the_user_gives_it_a_value() {
    let (desk, opened) = started(&[toasts()]);
    let toasts = window(&opened, "acme.toasts");
    assert_eq!(get(&desk, &toasts, "seconds").ok(), 5);
    assert!(set(&desk, &toasts, "seconds", &json!(8)).ok().is_null());
    assert_eq!(heard_by(&desk, &toasts), [changed(8)]);
    set(&desk, &toasts, "seconds", &json!(8)).ok();
    assert!(heard_by(&desk, &toasts).is_empty(), "nothing changed");
    assert_eq!(get(&desk, &toasts, "seconds").ok(), 8);
    assert_eq!(get(&desk, &toasts, "place").ok(), "corner");

    set(&desk, &toasts, "seconds", &Value::Null).ok();
    assert_eq!(heard_by(&desk, &toasts), [changed(5)]);
    assert_eq!(get(&desk, &toasts, "seconds").ok(), 5);
}

#[test]
fn a_module_sets_only_its_own_settings_to_values_they_allow() {
    let dock = json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js"});
    let (desk, opened) = started(&[toasts(), dock]);
    let toasts = window(&opened, "acme.toasts");
    let refused = [
        ("seconds", json!(0)),
        ("seconds", json!("8")),
        ("seconds", json!(1.5)),
    ];
    for (name, value) in refused.into_iter().chain([("place", json!("left"))]) {
        let (code, _) = set(&desk, &toasts, name, &value).error();
        assert_eq!(code, ErrorCode::InvalidInput, "{name} {value}");
    }
    assert_eq!(get(&desk, &toasts, "seconds").ok(), 5);

    let (code, message) = get(&desk, &window(&opened, "acme.dock"), "seconds").error();
    assert_eq!(code, ErrorCode::NotFound);
    assert_eq!(message, "module `acme.dock` declares no setting `seconds`");
    let app = desk.call(&window(&opened, "blotter"), Command::GetSetting, &json!({}));
    assert_eq!(app.error().0, ErrorCode::PermissionDenied);
}

#[test]
fn nobody_reads_or_sets_a_setting_while_the_desk_is_locked() {
    let (desk, opened) = signed_in_with(&[toasts()]);
    let toasts = window(&opened, "acme.toasts");
    desk.idle();
    assert_eq!(
        get(&desk, &toasts, "seconds").error().0,
        ErrorCode::Unauthenticated
    );
    assert_eq!(
        set(&desk, &toasts, "seconds", &json!(8)).error().0,
        ErrorCode::Unauthenticated
    );
    desk.come_back();
    assert_eq!(get(&desk, &toasts, "seconds").ok(), 5);
}
