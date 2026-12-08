//! Acceptance: a module calls only from its own page, gets the module commands no app gets, and
//! hears which permission it lacks.

use serde_json::{Value, json};

use super::{
    ANSWER, CHART, COMMANDS, DOCK, DOCK_ITEMS, GET_SETTING, INSPECT, INTERCEPT, JOIN, LIST, LISTEN,
    MODULE, MONITORS, NEWS, ON_SYSTEM, POST, RESERVE, SESSION, SET_SETTING, SHORTCUT, SHOW, TOKEN,
    VERDICT, WATCH, assert_denied, desk, dock_label, invoke, label, module_page,
};

#[test]
fn only_the_module_that_resolves_intents_answers_choices() {
    let desk = desk();
    let news = label(&desk, "news");
    assert_denied(&desk, &[("an app answering", news.as_str(), NEWS, ANSWER)]);
    let dock = dock_label(&desk);
    let declined = json!({ "id": 1, "index": null });
    let answered = invoke(&desk, &dock, module_page(), ANSWER, declined).unwrap_err();
    let needs =
        "module `acme.dock` needs the `intents.resolve` permission in its qordia-module.json";
    assert!(answered.contains(needs), "{answered}");
}

#[test]
fn a_module_reads_the_session_which_is_null_on_a_desk_nobody_signs_in_to() {
    let desk = desk();
    let session = invoke(&desk, &dock_label(&desk), module_page(), SESSION, json!({}));
    assert_eq!(session, Ok(Value::Null));
}

#[test]
fn a_module_keeps_an_edge_of_the_screen_only_with_screen_reserve() {
    let desk = desk();
    let reserved = json!({ "reserved": { "edge": "left", "thickness": 56 } });
    let dock = dock_label(&desk);
    let refused = invoke(&desk, &dock, module_page(), RESERVE, reserved).unwrap_err();
    let needs = "module `acme.dock` needs the `screen.reserve` permission";
    assert!(refused.contains(needs), "{refused}");
}

#[test]
fn a_module_calls_from_its_own_page_and_hears_what_permission_it_lacks() {
    let desk = desk();
    let dock = dock_label(&desk);
    let shown = invoke(&desk, &dock, module_page(), SHOW, json!({ "shown": true }));
    assert_eq!(shown, Ok(Value::Null));
    let monitors = invoke(&desk, &dock, module_page(), MONITORS, json!({}));
    assert!(monitors.unwrap().is_array());
    let me = invoke(&desk, &dock, module_page(), MODULE, json!({})).unwrap();
    assert_eq!(me["id"], "acme.dock");
    for list in [COMMANDS, DOCK_ITEMS] {
        assert_eq!(
            invoke(&desk, &dock, module_page(), list, json!({})),
            Ok(json!([]))
        );
    }
    // Past the ACL, the module may read and set only the settings it declares.
    let setting = json!({ "setting": "position", "value": "top" });
    for call in [GET_SETTING, SET_SETTING] {
        let error = invoke(&desk, &dock, module_page(), call, setting.clone()).unwrap_err();
        assert!(error.contains("no setting `position`"), "{error}");
    }
    let channel = json!({ "channel": "__CHANNEL__:7" });
    let watched = invoke(&desk, &dock, module_page(), WATCH, channel);
    assert_eq!(watched, Ok(Value::Null));
    let posted = invoke(
        &desk,
        &dock,
        module_page(),
        POST,
        json!({ "message": "{}" }),
    );
    assert!(posted.unwrap_err().contains("not connected"));
    // Past the ACL, the runtime names the file to change.
    let listed = invoke(&desk, &dock, module_page(), LIST, json!({})).unwrap_err();
    assert!(
        listed.contains(
            "module `acme.dock` needs the `apps.launch` permission in its qordia-module.json"
        ),
        "{listed}"
    );
    let listening = json!({ "listening": true });
    let listened = invoke(&desk, &dock, module_page(), LISTEN, listening).unwrap_err();
    let needs = "module `acme.dock` needs the `notifications.manage` permission";
    assert!(listened.contains(needs), "{listened}");
    let created = json!({ "created": { "id": "1", "app": { "appId": "news", "title": "News" },
        "title": "Filled", "actions": [] } });
    let shown = invoke(&desk, &dock, module_page(), ON_SYSTEM, created).unwrap_err();
    assert!(shown.contains(needs), "{shown}");
    let joining = json!({ "instanceId": "x", "channelId": null });
    let joined = invoke(&desk, &dock, module_page(), JOIN, joining).unwrap_err();
    assert!(
        joined.contains("needs the `channels.manage` permission"),
        "{joined}"
    );
    let inspected = invoke(&desk, &dock, module_page(), INSPECT, json!({})).unwrap_err();
    assert!(
        inspected.contains("needs the `desk.inspect` permission"),
        "{inspected}"
    );
}

#[test]
fn only_a_module_granted_broadcasts_intercept_sees_broadcasts_first() {
    let desk = desk();
    let dock = dock_label(&desk);
    let interceptor = json!({ "interceptor": "acme.dock.broadcasts", "listening": true });
    for (call, args) in [(INTERCEPT, interceptor), (VERDICT, json!({ "id": 1 }))] {
        let refused = invoke(&desk, &dock, module_page(), call, args).unwrap_err();
        let needs = "module `acme.dock` needs the `broadcasts.intercept` permission";
        assert!(refused.contains(needs), "{refused}");
    }
}

#[test]
fn a_module_page_is_its_own() {
    let desk = desk();
    let (dock, app) = (dock_label(&desk), label(&desk, "acme-dock"));
    let cases = [
        ("an app's command", dock.as_str(), module_page(), TOKEN),
        ("the desk's hotkeys", &dock, module_page(), SHORTCUT),
        ("the module's label on a remote page", &dock, CHART, SHOW),
        ("the app that shares the module's key", &app, DOCK, SHOW),
        (
            "that app's window on the module's page",
            &app,
            module_page(),
            LIST,
        ),
    ];
    assert_denied(&desk, &cases);
    // The app may ask which module it is, and hears it is none.
    assert_eq!(
        invoke(&desk, &app, DOCK, MODULE, json!({})),
        Ok(Value::Null)
    );
}
