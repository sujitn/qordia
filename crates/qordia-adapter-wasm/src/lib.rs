//! The FDC3 agent compiled to WebAssembly for `@qordia/testing`: the agent the runtime runs, so
//! app tests exercise the one implementation. Only strings and numbers cross the boundary, so
//! the same code runs in native tests.
#![forbid(unsafe_code)]

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_fdc3::{Agent, AgentMessage, Directory, Input, Outbox};
use serde::Serialize;
use url::Url;
use wasm_bindgen::prelude::wasm_bindgen;

/// Where a test desk's manifest claims to come from. Relative URLs, such as image paths,
/// resolve against it as they would for a desk served over https.
const LOCATION: &str = "https://desk.example/qordia.json";

/// A test desk: the agent for the apps of one platform manifest.
#[wasm_bindgen]
pub struct Desk {
    agent: Agent,
    ids: SequentialIdGen,
}

/// What the agent did, as JSON for the test kit.
#[derive(Serialize)]
struct Done<'a> {
    /// Each message, with the instance it goes to, in order.
    messages: Vec<Delivery<'a>>,
    /// The app instances to start.
    launches: Vec<Started<'a>>,
}

#[derive(Serialize)]
struct Delivery<'a> {
    to: &'a str,
    message: &'a AgentMessage,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Started<'a> {
    instance_id: &'a str,
    app_id: &'a str,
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
        Ok(Self {
            agent: Agent::new(Directory::new(&manifest)),
            ids: SequentialIdGen::new(),
        })
    }

    /// Connects the instance `instance_id` of the app `app_id`, at `now` (milliseconds since
    /// the Unix epoch), as its window would. Returns what the agent did, as JSON:
    /// `{ "messages": [{ "to", "message" }], "launches": [{ "instanceId", "appId" }] }`.
    ///
    /// # Errors
    ///
    /// When the manifest has no such app, or the desk has as many instances as it can hold.
    pub fn connect(&mut self, instance_id: &str, app_id: &str, now: u64) -> Result<String, String> {
        let instance = InstanceId::parse(instance_id).map_err(|e| e.to_string())?;
        let app = AppId::parse(app_id).map_err(|e| e.to_string())?;
        self.handle(now, Input::Connected { instance, app })
    }

    /// Takes `message`, the JSON an instance sent, at `now`. Returns what the agent did, as
    /// [`Desk::connect`] does.
    ///
    /// # Errors
    ///
    /// When the instance is not connected, or the message is not an FDC3 request.
    pub fn receive(
        &mut self,
        instance_id: &str,
        message: &str,
        now: u64,
    ) -> Result<String, String> {
        let from = InstanceId::parse(instance_id).map_err(|e| e.to_string())?;
        self.handle(
            now,
            Input::Message {
                from: &from,
                json: message,
            },
        )
    }
}

impl Desk {
    fn handle(&mut self, now: u64, input: Input<'_>) -> Result<String, String> {
        let now = Timestamp::from_millis(now);
        let outbox = self
            .agent
            .handle(now, &self.ids, input)
            .map_err(|e| e.to_string())?;
        serde_json::to_string(&done(&outbox)).map_err(|e| e.to_string())
    }
}

fn done(outbox: &Outbox) -> Done<'_> {
    let messages = outbox.messages().iter();
    let launches = outbox.launches().iter();
    Done {
        messages: messages
            .map(|(to, message)| Delivery {
                to: to.as_str(),
                message,
            })
            .collect(),
        launches: launches
            .map(|launch| Started {
                instance_id: launch.instance.as_str(),
                app_id: launch.app.as_str(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const MANIFEST: &str = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
        {"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"},
         "icons": [{"src": "icons/blotter.png"}]}
    ]}"#;

    fn request(kind: &str, payload: &Value) -> String {
        let meta = json!({ "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" });
        json!({ "type": kind, "meta": meta, "payload": payload }).to_string()
    }

    #[test]
    fn a_connected_instance_is_answered() {
        let mut desk = Desk::new(MANIFEST).unwrap();
        let connected = desk.connect("b1", "blotter", 0).unwrap();
        assert_eq!(connected, r#"{"messages":[],"launches":[]}"#);
        let out = desk.receive("b1", &request("getInfoRequest", &json!({})), 0);
        let out: Value = serde_json::from_str(&out.unwrap()).unwrap();
        let info = &out["messages"][0];
        assert_eq!(info["to"], "b1");
        assert_eq!(info["message"]["type"], "getInfoResponse");
        let icon = &info["message"]["payload"]["implementationMetadata"]["appMetadata"]["icons"];
        assert_eq!(icon[0]["src"], "https://desk.example/icons/blotter.png");
        let stranger = desk.receive("stranger", &request("getInfoRequest", &json!({})), 0);
        assert!(stranger.is_err());
    }

    #[test]
    fn launches_are_reported_with_their_instance_ids() {
        let mut desk = Desk::new(MANIFEST).unwrap();
        desk.connect("b1", "blotter", 0).unwrap();
        let open = request("openRequest", &json!({ "app": { "appId": "blotter" } }));
        let out: Value = serde_json::from_str(&desk.receive("b1", &open, 0).unwrap()).unwrap();
        let launch = &out["launches"][0];
        assert_eq!(launch["appId"], "blotter");
        let instance = launch["instanceId"].as_str().unwrap();
        let started = desk.connect(instance, "blotter", 0).unwrap();
        let started: Value = serde_json::from_str(&started).unwrap();
        assert_eq!(started["messages"][0]["message"]["type"], "openResponse");
    }

    #[test]
    fn mistakes_are_reported_as_text() {
        let problems = Desk::new(r#"{"apps": []}"#).err().unwrap();
        assert!(problems.contains("platform"), "{problems}");
        let mut desk = Desk::new(MANIFEST).unwrap();
        assert_eq!(
            desk.connect("c1", "chart", 0).unwrap_err(),
            "the manifest has no app `chart`"
        );
        assert!(desk.connect("c1", "", 0).is_err());
        assert!(desk.connect("", "blotter", 0).is_err());
        desk.connect("b1", "blotter", 0).unwrap();
        let malformed = desk.receive("b1", "{}", 0).unwrap_err();
        assert!(malformed.starts_with("malformed message"), "{malformed}");
        assert!(desk.receive("", "{}", 0).is_err());
    }
}
