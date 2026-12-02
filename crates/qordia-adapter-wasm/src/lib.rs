//! The FDC3 agent compiled to WebAssembly for `@qordia/testing`: the agent the runtime runs, so
//! app tests exercise the one implementation. Only strings and numbers cross the boundary, so
//! the same code runs in native tests.
#![forbid(unsafe_code)]

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_fdc3::{Agent, AgentMessage, Directory, Input};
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

/// One message for one instance.
#[derive(Serialize)]
struct Delivery<'a> {
    to: &'a str,
    message: &'a AgentMessage,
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

    /// Connects a new instance of the app `app_id`, at `now` (milliseconds since the Unix
    /// epoch), and returns its instance id.
    ///
    /// # Errors
    ///
    /// When the manifest has no such app, or the desk has as many instances as it can hold.
    pub fn connect(&mut self, app_id: &str, now: u64) -> Result<String, String> {
        let app = AppId::parse(app_id).map_err(|e| e.to_string())?;
        let instance = InstanceId::generate(&self.ids);
        let id = instance.to_string();
        self.handle(now, Input::Connected { instance, app })?;
        Ok(id)
    }

    /// Takes `message`, the JSON an instance sent, at `now`. Returns what to deliver, as
    /// JSON: `[{ "to": "<instance id>", "message": { ... } }]`, in order.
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
        let deliveries: Vec<_> = outbox
            .messages()
            .iter()
            .map(|(to, message)| Delivery {
                to: to.as_str(),
                message,
            })
            .collect();
        serde_json::to_string(&deliveries).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const MANIFEST: &str = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
        {"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"}}
    ]}"#;

    #[test]
    fn a_connected_instance_is_answered() {
        let mut desk = Desk::new(MANIFEST).unwrap();
        let instance = desk.connect("blotter", 0).unwrap();
        let request = json!({
            "type": "getInfoRequest",
            "meta": { "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" },
            "payload": {}
        });
        let out = desk.receive(&instance, &request.to_string(), 0).unwrap();
        let out: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(out[0]["to"], instance.as_str());
        assert_eq!(out[0]["message"]["type"], "getInfoResponse");
        assert!(desk.receive("stranger", &request.to_string(), 0).is_err());
    }

    #[test]
    fn mistakes_are_reported_as_text() {
        let problems = Desk::new(r#"{"apps": []}"#).err().unwrap();
        assert!(problems.contains("platform"), "{problems}");
        let mut desk = Desk::new(MANIFEST).unwrap();
        assert_eq!(
            desk.connect("chart", 0).unwrap_err(),
            "the manifest has no app `chart`"
        );
        assert!(desk.connect("", 0).is_err());
        let instance = desk.connect("blotter", 0).unwrap();
        let malformed = desk.receive(&instance, "{}", 0).unwrap_err();
        assert!(malformed.starts_with("malformed message"), "{malformed}");
        assert!(desk.receive("", "{}", 0).is_err());
    }
}
