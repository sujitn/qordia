//! The Qordia runtime compiled to WebAssembly for `@qordia/testing`: the one the shell runs, with
//! its windows in memory, so app tests exercise the one implementation. Only strings and numbers
//! cross the boundary, so the same code runs in native tests.
#![forbid(unsafe_code)]

use std::sync::Arc;

use qordia_core::fakes::{FakeClock, SequentialIdGen};
use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_runtime::{Event, EventSink, Ports, Runtime, RuntimeError};
use qordia_windows::HostEvent;
use qordia_windows::fakes::{FakeWindowHost, Request};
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
    clock: Arc<FakeClock>,
}

/// What the runtime did with one call, as JSON for the test kit.
#[derive(Serialize)]
struct Done {
    /// Each desktop agent message, with the instance it goes to, in order.
    messages: Vec<Delivery>,
    /// The app instances to start.
    launches: Vec<Started>,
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

/// Apps hear of events through the desktop agent only, until the platform SDK.
struct NoEvents;

impl EventSink for NoEvents {
    fn publish(&self, _event: &Event) {}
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
        let clock = Arc::new(FakeClock::new(Timestamp::EPOCH));
        let ports = Ports {
            host: host.clone(),
            ids: Arc::new(SequentialIdGen::new()),
            events: Arc::new(NoEvents),
            transport: sent.clone(),
            clock: clock.clone(),
        };
        Ok(Self {
            runtime: Runtime::new(manifest, ports),
            host,
            sent,
            clock,
        })
    }

    /// Opens a window of the app `app_id`, as the desk's user would, and returns its instance
    /// id.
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
    /// since the Unix epoch). Returns what the runtime did, as JSON:
    /// `{ "messages": [{ "to", "message" }], "launches": [{ "instanceId", "appId" }] }`.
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
    /// as [`Desk::connect`] does.
    ///
    /// # Errors
    ///
    /// When the instance is not connected, or the message is not an FDC3 request.
    pub fn receive(&self, instance_id: &str, message: &str, now: u64) -> Result<String, String> {
        self.act(instance_id, now, |instance| {
            self.runtime.fdc3_post(instance, message)
        })
    }
}

impl Desk {
    /// Runs one call from the page of `instance_id` at `now`, and reports all it led to.
    fn act(
        &self,
        instance_id: &str,
        now: u64,
        call: impl FnOnce(&InstanceId) -> Result<(), RuntimeError>,
    ) -> Result<String, String> {
        self.clock.set(Timestamp::from_millis(now));
        let instance = InstanceId::parse(instance_id).map_err(|e| e.to_string())?;
        call(&instance).map_err(|e| e.to_string())?;
        let done = self.settle()?;
        serde_json::to_string(&done).map_err(|e| e.to_string())
    }

    /// Opens and closes the windows the runtime asked for, all at once, and returns what it did.
    /// A report of a window asks for no more of them, so one pass is enough.
    fn settle(&self) -> Result<Done, String> {
        let mut launches = Vec::new();
        for request in self.host.take() {
            let report = match request {
                Request::Open(spec) => {
                    launches.push(Started {
                        instance_id: spec.instance.to_string(),
                        app_id: spec.app.to_string(),
                    });
                    HostEvent::Opened(spec.instance)
                }
                Request::Close(instance) => HostEvent::Closed(instance),
            };
            self.runtime
                .on_host_event(&report)
                .map_err(|e| e.to_string())?;
        }
        let messages = self.sent.take().into_iter();
        Ok(Done {
            messages: messages
                .map(|(to, message)| Delivery { to, message })
                .collect(),
            launches,
        })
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

    /// A desk with one blotter open and connected, and its instance id.
    fn connected() -> (Desk, String) {
        let desk = Desk::new(MANIFEST).unwrap();
        let blotter = desk.open("blotter").unwrap();
        let done = desk.connect(&blotter, 0).unwrap();
        assert_eq!(done, r#"{"messages":[],"launches":[]}"#);
        (desk, blotter)
    }

    #[test]
    fn a_connected_instance_is_answered() {
        let (desk, blotter) = connected();
        let out = desk.receive(&blotter, &request("getInfoRequest", &json!({})), 0);
        let out: Value = serde_json::from_str(&out.unwrap()).unwrap();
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
        let out: Value = serde_json::from_str(&desk.receive(&blotter, &open, 0).unwrap()).unwrap();
        let launch = &out["launches"][0];
        assert_eq!(launch["appId"], "blotter");
        let started = desk.connect(launch["instanceId"].as_str().unwrap(), 0);
        let started: Value = serde_json::from_str(&started.unwrap()).unwrap();
        assert_eq!(started["messages"][0]["message"]["type"], "openResponse");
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
    }
}
