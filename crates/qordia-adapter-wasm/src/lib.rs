//! The Qordia runtime compiled to WebAssembly for `@qordia/testing`: the one the shell runs, with
//! its windows in memory, so app tests exercise the one implementation. Only strings and numbers
//! cross the boundary, so the same code runs in native tests.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use qordia_core::fakes::{FakeClock, SequentialIdGen};
use qordia_core::{AppId, InstanceId, Timestamp, lock};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_permissions::Command;
use qordia_runtime::{Answer, Caller, EventSink, Ports, Runtime, RuntimeError};
use qordia_types::PlatformError;
use qordia_types::windows_v1::WindowEvent;
use qordia_windows::fakes::{FakeWindowHost, Request};
use qordia_windows::{HostEvent, Position, WindowSpec, WindowState};
use serde::Serialize;
use serde_json::Value;
use url::Url;
use wasm_bindgen::prelude::wasm_bindgen;

/// Where a test desk's manifest claims to come from. Relative URLs, such as image paths,
/// resolve against it as they would for a desk served over https.
const LOCATION: &str = "https://desk.example/qordia.json";

/// A test desk: the runtime for the apps of one platform manifest.
#[wasm_bindgen]
pub struct Desk {
    runtime: Runtime,
    host: Arc<FakeWindowHost>,
    sent: Arc<RecordingTransport>,
    events: Arc<Events>,
    clock: Arc<FakeClock>,
    /// The window with the keyboard.
    focused: Cell<Option<InstanceId>>,
}

/// What the runtime did with one call, as JSON for the test kit.
#[derive(Serialize)]
struct Done {
    /// Each desktop agent message, with the instance it goes to, in order.
    messages: Vec<Delivery>,
    /// What happened to windows, with the instances that may hear of it, in order.
    events: Vec<Happened>,
    /// The app instances to start.
    launches: Vec<Started>,
    /// The answer to a call, as `{ "Ok" }` or `{ "Err" }`.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<Result<Answer, PlatformError>>,
}

#[derive(Serialize)]
struct Delivery {
    to: String,
    message: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    instance_id: String,
    app_id: String,
}

#[derive(Serialize)]
struct Happened {
    to: Vec<String>,
    event: WindowEvent,
}

/// Keeps the events of one call.
#[derive(Default)]
struct Events(Mutex<Vec<Happened>>);

impl EventSink for Events {
    fn publish(&self, event: &WindowEvent, audience: &[InstanceId]) {
        lock(&self.0).push(Happened {
            to: audience.iter().map(ToString::to_string).collect(),
            event: event.clone(),
        });
    }
}

#[wasm_bindgen]
impl Desk {
    /// A desk for `manifest`, a platform manifest (`qordia.json`) as JSON.
    ///
    /// # Errors
    ///
    /// The manifest's problems, each with its fix.
    #[wasm_bindgen(constructor)]
    pub fn new(manifest: &str) -> Result<Desk, String> {
        let location = Url::parse(LOCATION).map_err(|e| e.to_string())?;
        let manifest =
            qordia_manifest::parse(manifest.as_bytes(), &location).map_err(|e| e.to_string())?;
        let host = Arc::new(FakeWindowHost::new());
        let sent = Arc::new(RecordingTransport::new());
        let events = Arc::new(Events::default());
        let clock = Arc::new(FakeClock::new(Timestamp::EPOCH));
        let ports = Ports {
            host: host.clone(),
            ids: Arc::new(SequentialIdGen::new()),
            events: events.clone(),
            transport: sent.clone(),
            clock: clock.clone(),
        };
        Ok(Self {
            runtime: Runtime::new(manifest, ports),
            host,
            sent,
            events,
            clock,
            focused: Cell::new(None),
        })
    }

    /// Opens a window of the app `app_id`, as the desk's user would, and returns its instance
    /// id. The next input reports what else that did.
    ///
    /// # Errors
    ///
    /// When the manifest has no such app, or the desk has as many windows as it can hold.
    pub fn open(&self, app_id: &str) -> Result<String, String> {
        let app = AppId::parse(app_id).map_err(|e| e.to_string())?;
        let instance = self.runtime.launch_app(&app).map_err(|e| e.to_string())?;
        self.settle()?;
        Ok(instance.to_string())
    }

    /// The page in the window of `instance_id` joins the desktop agent, at `now` (milliseconds
    /// since the Unix epoch). Returns what the runtime did, as JSON.
    ///
    /// # Errors
    ///
    /// When no such window is open.
    pub fn connect(&self, instance_id: &str, now: u64) -> Result<String, String> {
        self.act(instance_id, now, |instance| {
            self.runtime.fdc3_connect(instance, || {})
        })
    }

    /// Takes `message`, the FDC3 JSON an instance sent, at `now`. Returns what the runtime did,
    /// as JSON.
    ///
    /// # Errors
    ///
    /// When the instance is not connected, or the message is not an FDC3 request.
    pub fn receive(&self, instance_id: &str, message: &str, now: u64) -> Result<String, String> {
        self.act(instance_id, now, |instance| {
            self.runtime.fdc3_post(instance, message)
        })
    }

    /// Runs `command` with `args`, as JSON, for the page in the window of `instance_id`, at
    /// `now`. Returns what the runtime did, as JSON, with the answer.
    ///
    /// # Errors
    ///
    /// When the instance id or the JSON is malformed, or there is no such command.
    pub fn call(
        &self,
        instance_id: &str,
        command: &str,
        args: &str,
        now: u64,
    ) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        let caller = Caller::App(InstanceId::parse(instance_id).map_err(|e| e.to_string())?);
        let known = Command::named(command);
        let command = known.ok_or_else(|| format!("no command is named `{command}`"))?;
        let args: Value = serde_json::from_str(args).map_err(|e| e.to_string())?;
        let answer = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&answer);
        let reply = move |given| {
            *lock(&slot) = Some(given);
        };
        self.runtime.call(&caller, command, &args, Box::new(reply));
        self.done(Some(&answer))
    }
}

/// Where a call's answer arrives.
type Slot = Mutex<Option<Result<Answer, PlatformError>>>;

impl Desk {
    /// Runs one input from the page of `instance_id` at `now`, and reports all it led to.
    fn act(
        &self,
        instance_id: &str,
        now: u64,
        input: impl FnOnce(&InstanceId) -> Result<(), RuntimeError>,
    ) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        let instance = InstanceId::parse(instance_id).map_err(|e| e.to_string())?;
        input(&instance).map_err(|e| e.to_string())?;
        self.done(None)
    }

    /// What the runtime did, as JSON, with any answer.
    fn done(&self, answer: Option<&Slot>) -> Result<String, String> {
        let launches = self.settle()?;
        let messages = self.sent.take().into_iter();
        let done = Done {
            messages: messages
                .map(|(to, message)| Delivery { to, message })
                .collect(),
            events: std::mem::take(&mut *lock(&self.events.0)),
            launches,
            answer: answer.and_then(|slot| lock(slot).take()),
        };
        serde_json::to_string(&done).map_err(|e| e.to_string())
    }

    /// Does at once what the runtime asked of its window host, and returns the windows it
    /// opened. Every window is open once this returns, so no call waits for one, and one pass is
    /// enough.
    fn settle(&self) -> Result<Vec<Started>, String> {
        let mut launches = Vec::new();
        for request in self.host.take() {
            if let Request::Open(spec) = &request {
                launches.push(Started {
                    instance_id: spec.instance.to_string(),
                    app_id: spec.app.to_string(),
                });
            }
            for report in self.reports(request) {
                let taken = self.runtime.on_host_event(&report);
                taken.map_err(|e| e.to_string())?;
            }
        }
        Ok(launches)
    }

    /// What a desktop would report after `request`. New windows open at its top left corner
    /// unless told otherwise, with the keyboard.
    fn reports(&self, request: Request) -> Vec<HostEvent> {
        let focus = |instance: &InstanceId, focused| HostEvent::Focused {
            instance: instance.clone(),
            focused,
        };
        let blur = |next: &InstanceId| {
            let last = self.focused.replace(Some(next.clone()));
            let last = last.filter(|last| last != next);
            last.map(|last| focus(&last, false))
        };
        match request {
            Request::Open(WindowSpec {
                instance,
                position,
                size,
                ..
            }) => {
                let state = WindowState {
                    position: position.unwrap_or(Position { x: 0, y: 0 }),
                    size,
                    focused: true,
                };
                let blurred = blur(&instance);
                let opened = HostEvent::Opened { instance, state };
                blurred.into_iter().chain([opened]).collect()
            }
            Request::Focus(instance) => {
                let blurred = blur(&instance);
                let focused = focus(&instance, true);
                blurred.into_iter().chain([focused]).collect()
            }
            Request::Move(instance, position) => vec![HostEvent::Moved { instance, position }],
            Request::Resize(instance, size) => vec![HostEvent::Resized { instance, size }],
            Request::Close(instance) => vec![HostEvent::Closed(instance)],
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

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

    /// A desk with one blotter open and connected, and its instance id.
    fn connected() -> (Desk, String) {
        let desk = Desk::new(MANIFEST).unwrap();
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
        let out = done(desk.receive(&blotter, &request("getInfoRequest", &json!({})), 0));
        let info = &out["messages"][0];
        assert_eq!(info["to"], blotter);
        assert_eq!(info["message"]["type"], "getInfoResponse");
        let icon = &info["message"]["payload"]["implementationMetadata"]["appMetadata"]["icons"];
        assert_eq!(icon[0]["src"], "https://desk.example/icons/blotter.png");
        let stranger = desk.receive("stranger", &request("getInfoRequest", &json!({})), 0);
        assert!(stranger.is_err());
    }

    #[test]
    fn launches_are_reported_with_their_instance_ids() {
        let (desk, blotter) = connected();
        let open = request("openRequest", &json!({ "app": { "appId": "blotter" } }));
        let out = done(desk.receive(&blotter, &open, 0));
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
            let mut out = done(desk.call(&first, command, &args.to_string(), 0));
            let events = out["events"].as_array().unwrap().iter().map(|happened| {
                assert_eq!(happened["to"], json!([first, second]));
                let event = &happened["event"];
                json!([event["window"]["instanceId"], event["type"]])
            });
            let events: Vec<Value> = events.collect();
            (out["answer"].take(), json!(events))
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
        let closed = done(desk.call(&first, "close_window", "{}", 0));
        assert_eq!(closed["events"][0]["event"]["type"], "app.closed");
    }

    #[test]
    fn mistakes_are_reported_as_text() {
        let problems = Desk::new(r#"{"apps": []}"#).err().unwrap();
        assert!(problems.contains("platform"), "{problems}");
        let (desk, blotter) = connected();
        assert_eq!(
            desk.open("chart").unwrap_err(),
            "the manifest has no app `chart`"
        );
        assert!(desk.open("").is_err());
        assert!(desk.connect("", 0).is_err());
        let malformed = desk.receive(&blotter, "{}", 0).unwrap_err();
        assert!(malformed.starts_with("malformed message"), "{malformed}");
        assert!(desk.receive("", "{}", 0).is_err());
        assert!(desk.call(&blotter, "format_disk", "{}", 0).is_err());
        assert!(desk.call(&blotter, "list_windows", "{", 0).is_err());
        assert!(desk.call("", "list_windows", "{}", 0).is_err());
    }
}
