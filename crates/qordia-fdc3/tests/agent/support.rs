//! A desk of three apps, blotter, heatmap and chart, on the agent, with fake ids and a fixed
//! clock.

use core::time::Duration;

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_fdc3::{Agent, Directory, Input, Launch, Outbox, Rejection};
use qordia_modules::Module;
use serde_json::{Value, json};
use url::Url;

pub(crate) const NOW: Timestamp = Timestamp::from_millis(1_796_211_045_123);

/// What a list of instance ids holds when it is empty.
pub(crate) const NOBODY: [&str; 0] = [];

pub(crate) const INSTRUMENT: &str = "fdc3.instrument";

pub(crate) fn instrument(ticker: &str) -> Value {
    json!({ "type": INSTRUMENT, "id": { "ticker": ticker } })
}

/// The metadata of a context `instance` of `app` sent at [`NOW`], saying nothing about it. Its
/// trace id, which the agent makes up, comes from `payload`, what the agent delivered.
pub(crate) fn metadata(app: &str, instance: &str, payload: &Value) -> Value {
    let trace_id = payload["metadata"]["traceId"].as_str().unwrap();
    json!({
        "source": { "appId": app, "instanceId": instance },
        "timestamp": NOW.to_iso8601(),
        "traceId": trace_id,
    })
}

/// The apps an `AppIntent` lists: each app id, with `/` and the instance id for an instance.
pub(crate) fn apps(app_intent: &Value) -> Vec<String> {
    let app = |app: &Value| {
        let id = app["appId"].as_str().unwrap();
        match app["instanceId"].as_str() {
            Some(instance) => format!("{id}/{instance}"),
            None => id.to_owned(),
        }
    };
    app_intent["apps"]
        .as_array()
        .unwrap()
        .iter()
        .map(app)
        .collect()
}

/// A message the agent sent: the instance it went to, and the message as JSON.
pub(crate) type Sent = (String, Value);

pub(crate) struct Desk {
    pub(crate) agent: Agent,
    ids: SequentialIdGen,
}

/// The module `id`, titled "Audit log", whose manifest contributes `intents`.
pub(crate) fn module(id: &str, intents: &Value) -> Module {
    let manifest = json!({ "id": id, "version": "1.2.0", "engine": "*", "title": "Audit log",
        "main": "index.js", "contributes": { "intents": intents } });
    let at = Url::parse(&format!("file:///desk/modules/{id}/qordia-module.json")).unwrap();
    qordia_modules::parse(manifest.to_string().as_bytes(), &at).unwrap()
}

impl Desk {
    pub(crate) fn new() -> Self {
        Self::with_modules(&[])
    }

    /// The desk, with `modules` besides its apps.
    pub(crate) fn with_modules(modules: &[Module]) -> Self {
        let text = r#"{"platform": {"id": "d", "name": "D"}, "apps": [
            {"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"},
             "version": "2.1.0", "tooltip": "Trades", "icons": [{"src": "https://acme.example/b.png"}],
             "interop": {"intents": {"listensFor": {
                "ViewOrders": {"contexts": ["fdc3.instrument"], "resultType": "fdc3.order"}}}}},
            {"appId": "heatmap", "title": "Heatmap", "type": "web", "details": {"url": "heatmap/index.html"},
             "interop": {"intents": {"listensFor": {
                "ViewChart": {"displayName": "Chart it", "contexts": ["fdc3.instrument", "fdc3.portfolio"]}}}}},
            {"appId": "chart", "title": "Chart", "type": "web", "details": {"url": "chart/index.html"},
             "interop": {"intents": {"listensFor": {
                "ViewChart": {"displayName": "View Chart", "contexts": ["fdc3.instrument"]},
                "ViewAnalysis": {"contexts": ["fdc3.instrument"], "resultType": "channel<fdc3.timeseries>"}}}}}
        ]}"#;
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let manifest = qordia_manifest::parse(text.as_bytes(), &location).unwrap();
        Self {
            agent: Agent::new(Directory::new(&manifest, modules)),
            ids: SequentialIdGen::new(),
        }
    }

    pub(crate) fn handle(&mut self, input: Input<'_>) -> Result<Outbox, Rejection> {
        self.agent.handle(NOW, &self.ids, input)
    }

    /// Gives the agent `input` once `after` has passed since [`NOW`].
    pub(crate) fn handle_at(
        &mut self,
        after: Duration,
        input: Input<'_>,
    ) -> Result<Outbox, Rejection> {
        self.agent
            .handle(NOW.saturating_add(after), &self.ids, input)
    }

    pub(crate) fn connect(&mut self, instance: &str, app: &str) -> InstanceId {
        let instance = InstanceId::parse(instance).unwrap();
        let app = AppId::parse(app).unwrap();
        self.handle(Input::Connected {
            instance: instance.clone(),
            app,
        })
        .unwrap();
        instance
    }

    /// Connects the instance `launch` started, as its window would, and returns what the agent
    /// sent.
    pub(crate) fn start(&mut self, launch: &Launch) -> Vec<Sent> {
        let input = Input::Connected {
            instance: launch.instance.clone(),
            app: launch.app.clone(),
        };
        sent(&self.handle(input).unwrap())
    }

    /// Lets `after` pass since [`NOW`], and returns what the agent sent.
    pub(crate) fn tick(&mut self, after: Duration) -> Vec<Sent> {
        sent(&self.handle_at(after, Input::Tick).unwrap())
    }

    /// Sends `open` from `from`, and returns what the agent sent and the instance it launched.
    pub(crate) fn open(
        &mut self,
        from: &InstanceId,
        payload: &Value,
    ) -> (Vec<Sent>, Option<Launch>) {
        self.post_launching(from, "openRequest", payload)
    }

    /// Sends a request, and returns what the agent sent and the instance it launched.
    pub(crate) fn post_launching(
        &mut self,
        from: &InstanceId,
        kind: &str,
        payload: &Value,
    ) -> (Vec<Sent>, Option<Launch>) {
        let json = request(kind, payload).to_string();
        let outbox = self.send(from, &json).unwrap();
        assert!(outbox.launches().len() <= 1);
        (sent(&outbox), outbox.launches().first().cloned())
    }

    /// Raises `intent`, or with `None` raises for the context, with `context` at `target` (none
    /// when null). Returns what the agent sent and the instance it launched.
    pub(crate) fn raise(
        &mut self,
        from: &InstanceId,
        intent: Option<&str>,
        context: &Value,
        target: &Value,
    ) -> (Vec<Sent>, Option<Launch>) {
        self.raise_saying(from, intent, context, target, None)
    }

    /// As [`Desk::raise`], saying `new_instance`.
    pub(crate) fn raise_saying(
        &mut self,
        from: &InstanceId,
        intent: Option<&str>,
        context: &Value,
        target: &Value,
        new_instance: Option<bool>,
    ) -> (Vec<Sent>, Option<Launch>) {
        let mut payload = json!({ "context": context, "newInstance": new_instance });
        if !target.is_null() {
            payload["app"] = target.clone();
        }
        let kind = if let Some(intent) = intent {
            payload["intent"] = json!(intent);
            "raiseIntentRequest"
        } else {
            "raiseIntentForContextRequest"
        };
        self.post_launching(from, kind, &payload)
    }

    /// Sends `handler`'s result for the intent event `event`, and returns what the agent sent.
    pub(crate) fn give_result(
        &mut self,
        handler: &InstanceId,
        event: &Value,
        result: &Value,
    ) -> Vec<Sent> {
        self.give_result_saying(handler, event, result, &Value::Null)
    }

    /// As [`Desk::give_result`], with `said` as its metadata.
    pub(crate) fn give_result_saying(
        &mut self,
        handler: &InstanceId,
        event: &Value,
        result: &Value,
        said: &Value,
    ) -> Vec<Sent> {
        let payload = json!({
            "intentEventUuid": event["meta"]["eventUuid"],
            "raiseIntentRequestUuid": "r1",
            "intentResult": result,
            "metadata": said,
        });
        self.post(handler, "intentResultRequest", &payload)
    }

    /// Closes `instance`, returning what the agent sent the others.
    pub(crate) fn close(&mut self, instance: &InstanceId) -> Vec<Sent> {
        sent(&self.handle(Input::Disconnected { instance }).unwrap())
    }

    /// The user puts `instance` on the user channel `channel`, or on none.
    pub(crate) fn set_user_channel(
        &mut self,
        instance: &InstanceId,
        channel: Option<&str>,
    ) -> Result<Vec<Sent>, Rejection> {
        let outbox = self.handle(Input::SetUserChannel { instance, channel })?;
        Ok(sent(&outbox))
    }

    pub(crate) fn send(&mut self, from: &InstanceId, json: &str) -> Result<Outbox, Rejection> {
        self.handle(Input::Message { from, json })
    }

    /// Sends a request and returns everything the agent sent.
    pub(crate) fn post(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Vec<Sent> {
        sent(
            &self
                .send(from, &request(kind, payload).to_string())
                .unwrap(),
        )
    }

    /// Sends a request and returns the one message the agent answers with.
    pub(crate) fn ask(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Value {
        let [(to, message)] = <[Sent; 1]>::try_from(self.post(from, kind, payload))
            .unwrap_or_else(|all| panic!("expected one message, got {all:?}"));
        assert_eq!(to, from.as_str());
        message
    }

    /// Sends a request and returns the payload it is answered with.
    pub(crate) fn answer(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Value {
        self.ask(from, kind, payload)["payload"].clone()
    }

    /// Sends a request and returns the error it is answered with, or null.
    pub(crate) fn error(&mut self, from: &InstanceId, kind: &str, payload: &Value) -> Value {
        self.ask(from, kind, payload)["payload"]["error"].clone()
    }

    /// Connects a blotter, `b1`, and a chart, `c1`.
    pub(crate) fn blotter_and_chart(&mut self) -> (InstanceId, InstanceId) {
        (self.connect("b1", "blotter"), self.connect("c1", "chart"))
    }

    /// Creates the app channel `id` from `from`.
    pub(crate) fn app_channel(&mut self, from: &InstanceId, id: &str) {
        let created = self.ask(
            from,
            "getOrCreateChannelRequest",
            &json!({ "channelId": id }),
        );
        assert_eq!(created["payload"]["channel"]["type"], "app", "{created}");
    }
}

pub(crate) fn request(kind: &str, payload: &Value) -> Value {
    json!({
        "type": kind,
        "meta": { "requestUuid": "r1", "timestamp": "2026-12-02T11:30:00.000Z" },
        "payload": payload,
    })
}

pub(crate) fn sent(outbox: &Outbox) -> Vec<Sent> {
    let transport = RecordingTransport::new();
    outbox.deliver(&transport);
    transport.take()
}

/// Has `instance` listen for `intent`, and returns what the agent sent.
pub(crate) fn listen_for(desk: &mut Desk, instance: &InstanceId, intent: &str) -> Vec<Sent> {
    let payload = json!({ "intent": intent });
    desk.post(instance, "addIntentListenerRequest", &payload)
}

/// The message types in `sent`, each with the instance it went to.
pub(crate) fn kinds<'a>(sent: &'a [Sent]) -> Vec<(&'a str, &'a str)> {
    let kind = |(to, message): &'a Sent| (to.as_str(), message["type"].as_str().unwrap_or(""));
    sent.iter().map(kind).collect()
}
