//! The test desk, called as the test kit calls it.
#![cfg(test)]

use qordia_adapter_wasm::Desk;
use serde_json::{Value, json};

const MANIFEST: &str = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
    {"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"},
     "icons": [{"src": "icons/blotter.png"}]}
]}"#;

fn request(kind: &str, payload: &Value) -> String {
    let meta = json!({ "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" });
    json!({ "type": kind, "meta": meta, "payload": payload }).to_string()
}

fn done(json: Result<String, String>) -> Value {
    serde_json::from_str(&json.unwrap()).unwrap()
}

/// Posts `message` as the page of `instance`.
fn post(desk: &Desk, instance: &str, message: &str) -> Value {
    let args = json!({ "message": message }).to_string();
    done(desk.call(0, instance, "fdc3_post", &args, 0))
}

/// A desk with one blotter open and connected, and its instance id.
fn connected() -> (Desk, String) {
    let desk = Desk::new(MANIFEST, "[]", 0, false).unwrap();
    desk.start().unwrap();
    let blotter = desk.open("blotter").unwrap();
    let joined = done(desk.connect(&blotter, 0));
    assert_eq!(joined["messages"], json!([]));
    assert_eq!(joined["launches"], json!([]));
    assert_eq!(joined["events"][0]["event"]["type"], "app.launched");
    (desk, blotter)
}

#[test]
fn a_connected_instance_is_answered() {
    let (desk, blotter) = connected();
    let request = request("getInfoRequest", &json!({}));
    let out = post(&desk, &blotter, &request);
    let info = &out["messages"][0];
    assert_eq!(info["to"], blotter);
    assert_eq!(info["message"]["type"], "getInfoResponse");
    let icon = &info["message"]["payload"]["implementationMetadata"]["appMetadata"]["icons"];
    assert_eq!(icon[0]["src"], "https://desk.example/icons/blotter.png");
    let stranger = post(&desk, "stranger", &request);
    assert_eq!(stranger["answers"][0][1]["Err"]["code"], "not_found");
}

#[test]
fn launches_are_reported_with_their_instance_ids() {
    let (desk, blotter) = connected();
    let open = request("openRequest", &json!({ "app": { "appId": "blotter" } }));
    let out = post(&desk, &blotter, &open);
    let launch = &out["launches"][0];
    assert_eq!(launch["appId"], "blotter");
    let started = done(desk.connect(launch["instanceId"].as_str().unwrap(), 0));
    assert_eq!(started["messages"][0]["message"]["type"], "openResponse");
}

#[test]
fn a_call_does_at_once_what_a_desktop_would() {
    let (desk, first) = connected();
    let second = desk.open("blotter").unwrap();
    desk.connect(&second, 0).unwrap();
    // The answer to a call, and each event it led to with its window.
    let call = |command, args: &Value| {
        let mut out = done(desk.call(0, &first, command, &args.to_string(), 0));
        let events = out["events"].as_array().unwrap().iter().map(|happened| {
            assert_eq!(happened["to"], json!([first, second]));
            let event = &happened["event"];
            json!([event["window"]["instanceId"], event["type"]])
        });
        let events: Vec<Value> = events.collect();
        (out["answers"][0][1].take(), json!(events))
    };
    let asked = json!({ "Ok": null });
    let id = json!({ "instanceId": first });
    let focused = json!([[second, "window.blurred"], [first, "window.focused"]]);
    assert_eq!(call("focus_window", &id), (asked.clone(), focused));
    assert_eq!(call("focus_window", &id), (asked.clone(), json!([])));
    let place = json!({ "instanceId": first, "position": { "x": 5, "y": 6 } });
    let moved = json!([[first, "window.moved"]]);
    assert_eq!(call("move_window", &place), (asked.clone(), moved));
    let larger = json!({ "instanceId": first, "size": { "width": 500, "height": 600 } });
    let resized = json!([[first, "window.resized"]]);
    assert_eq!(call("resize_window", &larger), (asked, resized));
    let (current, _) = call("current_window", &json!({}));
    assert_eq!(current["Ok"]["position"], place["position"]);
    assert_eq!(current["Ok"]["size"], larger["size"]);
    let (refused, _) = call("launch_app", &json!({ "appId": "blotter" }));
    assert_eq!(refused["Err"]["code"], "permission_denied");
    let closed = done(desk.call(0, &first, "close_window", "{}", 0));
    assert_eq!(closed["events"][0]["event"]["type"], "app.closed");
}

#[test]
fn a_user_has_signed_in_to_a_desk_that_needs_one() {
    let mut manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["platform"]["startWorkspace"] = json!("all");
    manifest["workspaces"] =
        json!([{ "id": "all", "title": "All", "apps": [{ "appId": "blotter" }] }]);
    manifest["auth"] = json!({
        "issuer": "https://login.acme.example", "clientId": "desk", "scopes": ["trades"],
        "session": { "maxMinutes": 60 },
    });
    manifest["apps"][0]["auth"] = json!({ "scopes": ["openid", "trades"] });
    let now = 1_796_211_045_000;
    let desk = Desk::new(&manifest.to_string(), "[]", now, false).unwrap();
    desk.start().unwrap();
    let blotter = desk.open("blotter").unwrap();
    let call =
        |command, args| done(desk.call(0, &blotter, command, args, now))["answers"][0][1].take();
    let token = call("get_token", r#"{ "scopes": ["trades"] }"#);
    assert_eq!(
        token["Ok"],
        "alice's token for offline_access openid trades"
    );
    assert_eq!(call("get_user", "{}")["Ok"]["id"], "alice");
    assert_eq!(
        call("list_windows", "{}")["Ok"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn mistakes_are_reported_as_text() {
    let problems = Desk::new(r#"{"apps": []}"#, "[]", 0, false).err().unwrap();
    assert!(problems.contains("platform"), "{problems}");
    let module = r#"[{"id": "acme.audit", "version": "1.0.0", "engine": ">=9", "title": "Audit",
        "main": "index.js"}]"#;
    let problems = Desk::new(MANIFEST, module, 0, false).err().unwrap();
    assert!(problems.contains("needs Qordia >=9"), "{problems}");
    // As in the runtime, a module that loses out on what it asked for still runs.
    let resolves = json!(["intents.resolve"]);
    let both = json!([
        {"id": "acme.a", "version": "1.0.0", "engine": "*", "title": "A", "main": "a.js",
         "permissions": resolves},
        {"id": "acme.b", "version": "1.0.0", "engine": "*", "title": "B", "main": "b.js",
         "permissions": resolves},
    ]);
    let desk = Desk::new(MANIFEST, &both.to_string(), 0, false).unwrap();
    assert_eq!(done(desk.start())["launches"].as_array().unwrap().len(), 2);
    let (desk, blotter) = connected();
    assert_eq!(
        desk.open("chart").unwrap_err(),
        "the manifest has no app `chart`"
    );
    assert!(desk.open("").is_err());
    assert!(desk.connect("", 0).is_err());
    let malformed = &post(&desk, &blotter, "{}")["answers"][0][1]["Err"]["message"];
    let malformed = malformed.as_str().unwrap();
    assert!(malformed.starts_with("malformed message"), "{malformed}");
    assert!(desk.call(0, &blotter, "format_disk", "{}", 0).is_err());
    assert!(desk.call(0, &blotter, "list_windows", "{", 0).is_err());
    assert!(desk.call(0, "", "list_windows", "{}", 0).is_err());
}

#[test]
fn monitors_a_test_gives_are_checked() {
    let (desk, _) = connected();
    assert!(desk.plug("[", 0).is_err());
    assert_eq!(
        desk.plug("[]", 0).unwrap_err(),
        "a desk has at least one monitor"
    );
    let rect = json!({"x": 0, "y": 0, "width": -1, "height": 1080});
    let monitor = |dpi: i64, rect: &serde_json::Value| {
        json!([{"name": null, "area": rect, "work": rect, "dpi": dpi}]).to_string()
    };
    assert!(desk.plug(&monitor(96, &rect), 0).is_err());
    let rect = json!({"x": 0, "y": 0, "width": 1920, "height": 1080});
    assert!(desk.plug(&monitor(0, &rect), 0).is_err());
    assert!(desk.plug(&monitor(96, &rect), 0).is_ok());
}

#[test]
fn a_modules_window_is_reported_as_the_desk_starts_and_calls_as_the_module() {
    let module = json!([{"id": "acme.audit", "version": "1.2.0", "engine": "*",
        "title": "Audit log", "main": "index.js", "permissions": ["apps.launch"]}]);
    let desk = Desk::new(MANIFEST, &module.to_string(), 0, false).unwrap();
    let started = done(desk.start());
    let launch = &started["launches"][0];
    assert_eq!(launch["appId"], "acme.audit");
    assert_eq!(launch["module"], true);
    let audit = launch["instanceId"].as_str().unwrap();
    let call = |instance, command| done(desk.call(0, instance, command, "{}", 0));
    let me = call(audit, "current_module")["answers"][0][1].take();
    assert_eq!(
        me["Ok"],
        json!({"id": "acme.audit", "version": "1.2.0", "title": "Audit log",
            "permissions": ["apps.launch"]})
    );
    let apps = call(audit, "list_apps")["answers"][0][1].take();
    assert_eq!(apps["Ok"][0]["appId"], "blotter");
    let blotter = desk.open("blotter").unwrap();
    let app = call(&blotter, "current_module")["answers"][0][1].take();
    assert_eq!(app, json!({ "Ok": null }));
}
