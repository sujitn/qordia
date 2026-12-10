//! Acceptance: an app or a module cannot call any IPC command outside its capability. Runs the
//! shell's real generated context (its real ACL, with the `qordia` plugin's permissions) on
//! Tauri's mock runtime, and the capabilities `grant` adds from the permission decisions.

use std::path::Path;
use std::sync::Arc;

use qordia_adapter_tauri::{
    SIGN_IN, SystemClock, grant, manage_pages, plugin, serve_modules, window_label,
};
use qordia_audit::{Auditor, fakes::origin};
use qordia_auth::fakes::{FakeBrowser, FakeEntropy, FakeIdp, FakePresence, MemorySecrets};
use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, AppKey};
use qordia_modules::Registry;
use qordia_modules::fakes::listed;
use qordia_runtime::fakes::{RecordingHotkeys, RecordingNotifier};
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
        hotkeys: Arc::new(RecordingHotkeys::default()),
        transport: pages,
        clock: Arc::new(SystemClock),
        idp: Arc::new(FakeIdp::default()),
        browser: Arc::new(FakeBrowser::default()),
        secrets: Arc::new(MemorySecrets::default()),
        presence: Arc::new(FakePresence::default()),
        entropy: Arc::new(FakeEntropy::default()),
        audit: Arc::new(Auditor::new(origin(), Arc::new(SystemClock), Vec::new())),
        telemetry: None,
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
        #[expect(
            clippy::disallowed_methods,
            reason = "the mock runtime makes no webview, so it needs no environment"
        )]
        let built = WebviewWindowBuilder::new(app, label, page).build();
        built.unwrap()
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
const RESERVE: &str = "plugin:qordia|reserve_edge";
const TOKEN: &str = "plugin:qordia|get_token";
const WATCH: &str = "plugin:qordia|watch_events";
const MODULE: &str = "plugin:qordia|current_module";
const NOTIFY: &str = "plugin:qordia|create_notification";
const LISTEN: &str = "plugin:qordia|listen_notifications";
const ON_SYSTEM: &str = "plugin:qordia|show_on_system";
const COMMANDS: &str = "plugin:qordia|list_commands";
const DOCK_ITEMS: &str = "plugin:qordia|list_dock_items";
const RUN: &str = "plugin:qordia|run_command";
const HANDLE: &str = "plugin:qordia|listen_command";
const CHOICES: &str = "plugin:qordia|listen_choices";
const INTERCEPT: &str = "plugin:qordia|listen_interceptor";
const VERDICT: &str = "plugin:qordia|answer_interceptor";
const GET_SETTING: &str = "plugin:qordia|get_setting";
const SET_SETTING: &str = "plugin:qordia|set_setting";
const JOIN: &str = "plugin:qordia|join_channel";
const SESSION: &str = "plugin:qordia|get_session";
const INSPECT: &str = "plugin:qordia|inspect_desk";
const SHORTCUT: &str = "plugin:global-shortcut|register";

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
}

#[test]
fn the_sign_in_page_signs_in_and_nothing_else() {
    let desk = desk();
    let session = invoke(&desk, SIGN_IN, local_page(), SESSION, json!({}));
    // The desk has no sign-in, so no session.
    assert_eq!(session.unwrap(), Value::Null);
    let why = "the sign-in page, for another call";
    let cases = [LIST, LAUNCH, NOTIFY].map(|command| (why, SIGN_IN, local_page(), command));
    assert_denied(&desk, &cases);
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
        ("an app without the permission", &news, NEWS, JOIN),
        ("Tauri's own commands", &chart, CHART, "plugin:window|close"),
        ("Tauri's own commands", &chart, CHART, "plugin:event|emit"),
        ("the desk's hotkeys", &chart, CHART, SHORTCUT),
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
            "the sign-in page's label on a remote page",
            SIGN_IN,
            CHART,
            SESSION,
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
fn an_app_is_denied_the_module_commands() {
    let desk = desk();
    let news = label(&desk, "news");
    let commands = [
        MONITORS,
        LISTEN,
        ON_SYSTEM,
        COMMANDS,
        SHOW,
        RUN,
        HANDLE,
        CHOICES,
        INTERCEPT,
        VERDICT,
        DOCK_ITEMS,
        GET_SETTING,
        SET_SETTING,
        INSPECT,
        SESSION,
        RESERVE,
    ];
    let cases = commands.map(|command| {
        (
            "an app, for a module's command",
            news.as_str(),
            NEWS,
            command,
        )
    });
    assert_denied(&desk, &cases);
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

mod modules;
