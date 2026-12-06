//! Acceptance: an app or a module cannot call any IPC command outside its capability. Runs the
//! shell's real generated context (its real ACL, with the `qordia` plugin's permissions) on
//! Tauri's mock runtime, and the capabilities `grant` adds from the permission decisions.

use std::path::Path;
use std::sync::Arc;

use qordia_adapter_tauri::{
    LAUNCHER, SystemClock, grant, manage_pages, plugin, serve_modules, window_label,
};
use qordia_auth::fakes::{FakeBrowser, FakeEntropy, FakeIdp, FakePresence, MemorySecrets};
use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, AppKey};
use qordia_modules::Registry;
use qordia_modules::fakes::listed;
use qordia_runtime::fakes::RecordingNotifier;
use qordia_runtime::{ManifestSource, Ports, Runtime, manifest_source};
use qordia_windows::Kind;
use qordia_windows::fakes::{FakeWindowHost, Request};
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
const DOCK: &str = "https://dock.acme.example";

/// `chart`, `dev`, `ipv6` and `acme-dock` may list and launch apps; `news` lists no permissions.
/// The app `acme-dock` has the key of the module `acme.dock`.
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
        app("acme-dock", DOCK, launch),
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

/// The page of the module `acme.dock`, as Tauri serves its scheme on this platform.
fn module_page() -> &'static str {
    if cfg!(windows) {
        "http://module-acme-dock.localhost/"
    } else {
        "module-acme-dock://localhost/"
    }
}

/// The module `acme.dock`, whose script is at a URL, granted `windows.manage` only.
fn modules(manifest: &qordia_manifest::Manifest) -> Registry {
    let dock = json!({"id": "acme.dock", "version": "1.0.0", "engine": "*", "title": "Dock",
        "main": "index.js", "permissions": ["windows.manage"]});
    let at = Url::parse("https://modules.acme.example/dock/qordia-module.json").unwrap();
    let dock = listed(qordia_modules::parse(dock.to_string().as_bytes(), &at).unwrap());
    let apps: Vec<AppId> = manifest.apps().iter().map(|app| app.id.clone()).collect();
    let (modules, problems) = Registry::build(vec![dock], &apps, &semver::Version::new(0, 0, 0));
    assert!(problems.is_empty(), "{problems:?}");
    modules
}

fn desk() -> App<MockRuntime> {
    let manifest = manifest();
    let modules = modules(&manifest);
    let builder = mock_builder().plugin(plugin());
    let builder = serve_modules(builder, modules.modules()).unwrap();
    let app = builder.build(crate::context()).unwrap();
    let pages = manage_pages(&app);
    let host = Arc::new(FakeWindowHost::new());
    let ports = Ports {
        host: host.clone(),
        state: Arc::new(MemoryStore::new()),
        sync: None,
        ids: Arc::new(SequentialIdGen::new()),
        events: pages.clone(),
        notifier: Arc::new(RecordingNotifier::default()),
        transport: pages,
        clock: Arc::new(SystemClock),
        idp: Arc::new(FakeIdp::default()),
        browser: Arc::new(FakeBrowser::default()),
        secrets: Arc::new(MemorySecrets::default()),
        presence: Arc::new(FakePresence::default()),
        entropy: Arc::new(FakeEntropy::default()),
    };
    let runtime = Arc::new(Runtime::new(manifest, modules, ports));
    grant(&app, &runtime.access(), &runtime.module_access()).unwrap();
    // The desk has no sign-in, so the module's window opens as it starts.
    runtime.start();
    let opened = host.take().into_iter().find_map(|request| match request {
        Request::Open(spec) if spec.kind == Kind::Module => {
            Some(window_label(spec.kind, &spec.key, &spec.instance))
        }
        _ => None,
    });
    app.manage(DockLabel(opened.unwrap()));
    app.manage(runtime);
    app
}

/// The label of the module `acme.dock`'s window.
struct DockLabel(String);

/// The label of a new window of `app`.
fn label(desk: &App<MockRuntime>, app: &str) -> String {
    let app = AppId::parse(app).unwrap();
    let instance = desk.state::<Arc<Runtime>>().launch_app(&app).unwrap();
    window_label(Kind::App, &AppKey::of(&app).unwrap(), &instance)
}

/// The label of the window of the module `acme.dock`.
fn dock_label(desk: &App<MockRuntime>) -> String {
    desk.state::<DockLabel>().0.clone()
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
const SHOW: &str = "plugin:qordia|show_window";
const MONITORS: &str = "plugin:qordia|list_monitors";
const TOKEN: &str = "plugin:qordia|get_token";
const WATCH: &str = "plugin:qordia|watch_events";
const MODULE: &str = "plugin:qordia|current_module";
const NOTIFY: &str = "plugin:qordia|create_notification";
const LISTEN: &str = "plugin:qordia|listen_notifications";
const COMMANDS: &str = "plugin:qordia|list_commands";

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
    // The built-in launcher, on its own local page.
    assert!(invoke(&desk, LAUNCHER, local_page(), LIST, json!({})).is_ok());
}

#[test]
fn every_app_may_talk_to_the_desktop_agent_notify_the_user_and_close_its_window() {
    let desk = desk();
    let news = label(&desk, "news");
    let posted = invoke(&desk, &news, NEWS, POST, json!({ "message": "{}" }));
    // Past the ACL, the agent refuses a page that has not joined it.
    let error = posted.unwrap_err();
    assert!(error.contains("not connected"), "{error}");
    // With no options, the user has nothing to choose.
    let chosen = invoke(&desk, &news, NEWS, CHOOSE, json!({ "appIntents": [] }));
    assert_eq!(chosen, Ok(Value::Null));
    let filled = json!({ "notification": { "title": "Filled" } });
    assert_eq!(invoke(&desk, &news, NEWS, NOTIFY, filled), Ok(json!("1")));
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
        ("an app, for a module's command", &news, NEWS, MONITORS),
        ("an app, for a module's command", &news, NEWS, LISTEN),
        ("an app, for a module's command", &news, NEWS, COMMANDS),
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
fn a_module_calls_from_its_own_page_and_hears_what_permission_it_lacks() {
    let desk = desk();
    let dock = dock_label(&desk);
    let shown = invoke(&desk, &dock, module_page(), SHOW, json!({ "shown": true }));
    assert_eq!(shown, Ok(Value::Null));
    let monitors = invoke(&desk, &dock, module_page(), MONITORS, json!({}));
    assert!(monitors.unwrap().is_array());
    let me = invoke(&desk, &dock, module_page(), MODULE, json!({})).unwrap();
    assert_eq!(me["id"], "acme.dock");
    let commands = invoke(&desk, &dock, module_page(), COMMANDS, json!({}));
    assert_eq!(commands, Ok(json!([])));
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
}

#[test]
fn a_module_page_is_its_own() {
    let desk = desk();
    let (dock, app) = (dock_label(&desk), label(&desk, "acme-dock"));
    let cases = [
        ("an app's command", dock.as_str(), module_page(), TOKEN),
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

/// `@qordia/protocol` reports arguments Tauri cannot read by the start of this text.
#[test]
fn tauri_names_bad_arguments_as_the_sdk_expects() {
    let desk = desk();
    let chart = label(&desk, "chart");
    let error = invoke(&desk, &chart, CHART, WATCH, json!({})).unwrap_err();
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
