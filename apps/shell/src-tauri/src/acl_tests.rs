//! Acceptance: an app cannot call any IPC command outside its capability. Runs the shell's
//! real generated context (its real ACL, with the `qordia` plugin's permissions) on Tauri's
//! mock runtime, and the capabilities `grant` adds from the permission decisions.

use std::path::Path;
use std::sync::Arc;

use qordia_adapter_tauri::{LAUNCHER, SystemClock, grant, manage_pages, plugin, window_label};
use qordia_auth::fakes::{FakeBrowser, FakeEntropy, FakeIdp, FakePresence, MemorySecrets};
use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, AppKey};
use qordia_modules::Registry;
use qordia_runtime::{ManifestSource, Ports, Runtime, manifest_source};
use qordia_windows::fakes::FakeWindowHost;
use qordia_workspace::fakes::MemoryStore;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

const CHART: &str = "https://charts.acme.example";
const NEWS: &str = "https://news.acme.example";

const DEV: &str = "http://localhost:5173";
const IPV6: &str = "http://[::1]:3000";

/// `chart`, `dev` and `ipv6` may list and launch apps; `news` lists no permissions.
fn manifest() -> qordia_manifest::Manifest {
    let app = |id: &str, url: &str, permissions: &str| {
        format!(
            r#"{{"appId": "{id}", "title": "{id}", "type": "web", "details": {{"url": "{url}/"}}, "permissions": [{permissions}]}}"#
        )
    };
    let launch = r#""apps.launch""#;
    let apps = [
        app("chart", CHART, launch),
        app("news", NEWS, ""),
        app("dev", DEV, launch),
        app("ipv6", IPV6, launch),
    ];
    let text = format!(
        r#"{{"platform": {{"id": "acl", "name": "ACL"}}, "apps": [{}]}}"#,
        apps.join(",")
    );
    let location = Url::parse("file:///desk/qordia.json").unwrap();
    qordia_manifest::parse(text.as_bytes(), &location).unwrap()
}

/// The shell's own pages, as Tauri serves them on this platform.
fn local_page() -> &'static str {
    if cfg!(windows) {
        "http://tauri.localhost/index.html"
    } else {
        "tauri://localhost/index.html"
    }
}

fn desk() -> App<MockRuntime> {
    let app = mock_builder()
        .plugin(plugin())
        .build(crate::context())
        .unwrap();
    let pages = manage_pages(&app);
    let ports = Ports {
        host: Arc::new(FakeWindowHost::new()),
        state: Arc::new(MemoryStore::new()),
        sync: None,
        ids: Arc::new(SequentialIdGen::new()),
        events: pages.clone(),
        transport: pages,
        clock: Arc::new(SystemClock),
        idp: Arc::new(FakeIdp::default()),
        browser: Arc::new(FakeBrowser::default()),
        secrets: Arc::new(MemorySecrets::default()),
        presence: Arc::new(FakePresence::default()),
        entropy: Arc::new(FakeEntropy::default()),
    };
    let runtime = Arc::new(Runtime::new(manifest(), Registry::default(), ports));
    grant(&app, &runtime.access()).unwrap();
    app.manage(runtime);
    app
}

/// The label of a new window of `app`.
fn label(desk: &App<MockRuntime>, app: &str) -> String {
    let app = AppId::parse(app).unwrap();
    let instance = desk.state::<Arc<Runtime>>().launch_app(&app).unwrap();
    window_label(&AppKey::of(&app).unwrap(), &instance)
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
const POST: &str = "plugin:qordia|fdc3_post";
const CHOOSE: &str = "plugin:qordia|fdc3_choose_intent";
const CLOSE: &str = "plugin:qordia|close_window";
const ANSWER: &str = "plugin:qordia|answer_choice";

#[test]
fn an_app_runs_the_commands_its_permissions_grant() {
    let desk = desk();
    let chart = label(&desk, "chart");
    let listed = invoke(&desk, &chart, CHART, LIST, json!({})).unwrap();
    assert_eq!(listed[0]["appId"], "chart");
    assert_eq!(listed[1]["title"], "news");
    let unknown = invoke(&desk, &chart, CHART, LAUNCH, json!({ "appId": "nope" }));
    assert!(unknown.unwrap_err().contains("no app `nope`"));
    // Origins with a port, including an IPv6 loopback, match exactly.
    for (app, origin) in [("dev", DEV), ("ipv6", IPV6)] {
        let (window, page) = (label(&desk, app), format!("{origin}/x"));
        assert!(invoke(&desk, &window, &page, LIST, json!({})).is_ok());
    }
    // The built-in launcher and intent resolver, on their own local pages.
    assert!(invoke(&desk, LAUNCHER, local_page(), LIST, json!({})).is_ok());
    let declined = json!({ "index": null });
    assert!(invoke(&desk, "resolver-7", local_page(), ANSWER, declined).is_ok());
}

#[test]
fn every_app_may_talk_to_the_desktop_agent_and_close_its_window() {
    let desk = desk();
    let news = label(&desk, "news");
    let posted = invoke(&desk, &news, NEWS, POST, json!({ "message": "{}" }));
    // Past the ACL, the agent refuses a page that has not joined it.
    let error = posted.unwrap_err();
    assert!(error.contains("not connected"), "{error}");
    // With no options, the user has nothing to choose.
    let chosen = invoke(&desk, &news, NEWS, CHOOSE, json!({ "appIntents": [] }));
    assert_eq!(chosen, Ok(Value::Null));
    assert_eq!(
        invoke(&desk, &news, NEWS, CLOSE, json!({})),
        Ok(Value::Null)
    );
    let args = json!({ "instanceId": "another" });
    let unknown = invoke(&desk, &news, NEWS, CLOSE, args).unwrap_err();
    assert!(unknown.contains("no window is open"), "{unknown}");
}

#[test]
fn every_other_call_is_denied() {
    let desk = desk();
    let (chart, news, dev) = (
        label(&desk, "chart"),
        label(&desk, "news"),
        label(&desk, "dev"),
    );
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
        (
            "another port on the same host",
            &dev,
            "http://localhost:5174/",
            LIST,
        ),
        (
            "the same host with no port",
            &dev,
            "http://localhost/",
            LIST,
        ),
        (
            "an app's window on a local page",
            &chart,
            local_page(),
            LIST,
        ),
    ];
    assert_denied(&desk, &cases);
}

#[test]
fn only_the_resolver_answers_its_choice_and_it_does_nothing_else() {
    let desk = desk();
    let news = label(&desk, "news");
    let cases = [
        ("an app answering", news.as_str(), NEWS, ANSWER),
        (
            "the resolver posting FDC3",
            "resolver-1",
            local_page(),
            POST,
        ),
        (
            "the resolver's label on a remote page",
            "resolver-1",
            CHART,
            ANSWER,
        ),
    ];
    assert_denied(&desk, &cases);
}

/// `@qordia/protocol` reports arguments Tauri cannot read by the start of this text.
#[test]
fn tauri_names_bad_arguments_as_the_sdk_expects() {
    let desk = desk();
    let chart = label(&desk, "chart");
    let watch = "plugin:qordia|watch_events";
    let error = invoke(&desk, &chart, CHART, watch, json!({})).unwrap_err();
    assert!(
        error.trim_matches('"').starts_with("invalid args"),
        "{error}"
    );
}

/// Each call `(why, window, url, command)` is refused by the ACL.
fn assert_denied(desk: &App<MockRuntime>, cases: &[(&str, &str, &str, &str)]) {
    for &(why, window, url, command) in cases {
        // Tauri checks the ACL before it reads any argument.
        let result = invoke(desk, window, url, command, json!({}));
        assert!(
            result.is_err_and(|error| error.contains("not allowed")),
            "{why}: {command}"
        );
    }
}

#[test]
fn the_link_scheme_matches_the_deep_link_config() {
    let context: tauri::Context<MockRuntime> = crate::context();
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
