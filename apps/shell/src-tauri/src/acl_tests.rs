//! Acceptance: an app cannot call any IPC command outside its capability. Runs the shell's
//! real generated context (its real ACL, with the `qordia` plugin's permissions) on Tauri's
//! mock runtime, and the capabilities `grant` adds from the permission decisions.

use std::path::Path;
use std::sync::Arc;

use qordia_adapter_tauri::{LAUNCHER, LogEvents, grant, plugin, window_label};
use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, AppKey, InstanceId};
use qordia_runtime::{ManifestSource, Ports, Runtime, manifest_source};
use qordia_windows::fakes::FakeWindowHost;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

const CHART: &str = "https://charts.acme.example";
const NEWS: &str = "https://news.acme.example";

/// `chart` may list and launch apps; `news` lists no permissions.
fn manifest() -> qordia_manifest::Manifest {
    let text = format!(
        r#"{{"platform": {{"id": "acl", "name": "ACL"}}, "apps": [
            {{"appId": "chart", "title": "Chart", "type": "web", "details": {{"url": "{CHART}/app"}}, "permissions": ["apps.launch"]}},
            {{"appId": "news", "title": "News", "type": "web", "details": {{"url": "{NEWS}/"}}}}]}}"#
    );
    let location = Url::parse("file:///desk/qordia.json").unwrap();
    qordia_manifest::parse(text.as_bytes(), &location).unwrap()
}

fn desk() -> App<MockRuntime> {
    let app = mock_builder()
        .plugin(plugin())
        .build(tauri::generate_context!())
        .unwrap();
    let ports = Ports {
        host: Arc::new(FakeWindowHost::new()),
        ids: Arc::new(SequentialIdGen::new()),
        events: Arc::new(LogEvents),
    };
    let runtime = Arc::new(Runtime::new(manifest(), ports));
    grant(&app, &runtime.access()).unwrap();
    app.manage(runtime);
    app
}

/// The label of a window of `app`.
fn label(app: &str) -> String {
    let key = AppKey::of(&AppId::parse(app).unwrap()).unwrap();
    window_label(&key, &InstanceId::generate(&SequentialIdGen::new()))
}

/// Calls `command` with `args` from the window `label`, as a page at `url` would.
fn invoke(
    app: &App<MockRuntime>,
    label: &str,
    url: &str,
    command: &str,
    args: Value,
) -> Result<Value, String> {
    let window = app.get_webview_window(label).unwrap_or_else(|| {
        let page = WebviewUrl::External(Url::parse(url).unwrap());
        WebviewWindowBuilder::new(app, label, page).build().unwrap()
    });
    let request = InvokeRequest {
        cmd: command.to_owned(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: Url::parse(url).unwrap(),
        body: InvokeBody::Json(args),
        headers: tauri::http::HeaderMap::default(),
        invoke_key: INVOKE_KEY.to_owned(),
    };
    get_ipc_response(&window, request)
        .map(|body| body.deserialize::<Value>().unwrap())
        .map_err(|error| error.to_string())
}

const LIST: &str = "plugin:qordia|list_apps";
const LAUNCH: &str = "plugin:qordia|launch_app";

#[test]
fn an_app_runs_the_commands_its_permissions_grant() {
    let desk = desk();
    let chart = label("chart");
    let listed = invoke(&desk, &chart, CHART, LIST, json!({})).unwrap();
    assert_eq!(listed[0]["appId"], "chart");
    assert_eq!(listed[1]["title"], "News");
    let launched = invoke(&desk, &chart, CHART, LAUNCH, json!({ "appId": "news" }));
    assert!(launched.unwrap().is_string());
}

#[test]
fn every_other_call_is_denied() {
    let desk = desk();
    let (chart, news) = (label("chart"), label("news"));
    let cases = [
        ("an app without the permission", news.as_str(), NEWS, LIST),
        ("an app without the permission", &news, NEWS, LAUNCH),
        ("Tauri's own commands", &chart, CHART, "plugin:window|close"),
        ("Tauri's own commands", &chart, CHART, "plugin:event|emit"),
        (
            "the right origin in another app's window",
            &news,
            CHART,
            LIST,
        ),
        (
            "the app's window after it navigated elsewhere",
            &chart,
            "https://evil.example",
            LIST,
        ),
        (
            "the launcher's label on a remote page",
            LAUNCHER,
            CHART,
            LIST,
        ),
    ];
    for (why, window, url, command) in cases {
        // Tauri checks the ACL before it reads any argument.
        let result = invoke(&desk, window, url, command, json!({}));
        assert!(
            result.is_err_and(|error| error.contains("not allowed")),
            "{why}: {command}"
        );
    }
}

#[test]
fn the_link_scheme_matches_the_deep_link_config() {
    let context: tauri::Context<MockRuntime> = tauri::generate_context!();
    let schemes = &context.config().plugins.0["deep-link"]["desktop"]["schemes"];
    assert_eq!(schemes, &json!(["qordia"]));
    let link = "qordia://launch?manifest=https://desks.acme.example/q.json".to_owned();
    let source = manifest_source(&[link], Path::new("."), Path::new("."));
    assert!(matches!(
        source,
        Ok(ManifestSource::Url {
            from_link: true,
            ..
        })
    ));
}
