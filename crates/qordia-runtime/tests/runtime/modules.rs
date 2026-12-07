//! Modules: a window each while someone is signed in, which apps never see, calls with the
//! module's own permissions, and FDC3 as the module itself.

use core::time::Duration;

use qordia_core::InstanceId;
use qordia_permissions::Command;
use qordia_runtime::{Caller, Fetched, load_manifest, load_modules};
use qordia_types::ErrorCode;
use qordia_windows::fakes::Request;
use qordia_windows::{
    Content, Corner, HostError, HostEvent, Kind, Position, Size, Spot, WindowSpec,
};
use semver::Version;
use serde_json::{Value, json};
use url::Url;

use crate::choosing::desk_with_modules;
use crate::support::{
    CannedFetch, Desk, fixture, manifest_with_sign_in, no_fetch, now, sign_in, sign_in_page,
    signed_in_on,
};

fn audit() -> Value {
    json!({"id": "acme.audit", "version": "1.2.0", "engine": "*", "title": "Audit log",
        "main": "index.js", "permissions": ["apps.launch", "windows.manage"],
        "window": {"width": 480, "height": 360, "alwaysOnTop": true, "focusable": false}})
}

/// The module window that `requests` open.
fn module_open(requests: &[Request]) -> Option<&WindowSpec> {
    requests.iter().find_map(|request| match request {
        Request::Open(spec) if spec.kind == Kind::Module => Some(spec),
        _ => None,
    })
}

/// The window the desk asked for the module, since the last look.
pub(crate) fn module_window(desk: &Desk) -> WindowSpec {
    module_open(&desk.host.take()).unwrap().clone()
}

/// A desk where alice has signed in, with the module `acme.audit`. Every window has opened.
fn signed_in() -> (Desk, InstanceId) {
    let desk = desk_with_modules(manifest_with_sign_in(), &[audit()]);
    let mut opened = signed_in_on(&desk).into_iter();
    let audit = opened.find(|spec| spec.kind == Kind::Module).unwrap();
    (desk, audit.instance)
}

#[test]
fn a_module_window_opens_hidden_once_someone_signs_in() {
    let desk = desk_with_modules(manifest_with_sign_in(), &[audit()]);
    desk.runtime.start();
    let opened = desk.host.take();
    assert!(
        !opened.iter().any(|r| matches!(r, Request::Open(_))),
        "{opened:?}"
    );
    sign_in(&desk);
    let spec = module_window(&desk);
    let named = (spec.app.as_str(), spec.key.as_str(), spec.title.as_str());
    assert_eq!(named, ("acme.audit", "acme-audit", "Audit log"));
    let path = "/".to_owned();
    assert_eq!(spec.content, Content::Bundle { path });
    assert_eq!((spec.size.width(), spec.size.height()), (480, 360));
    assert!(spec.style.always_on_top && !spec.focusable);
}

#[test]
fn a_desk_without_sign_in_opens_its_modules_as_it_starts() {
    let manifest = now(load_manifest(&fixture("qordia.json"), &no_fetch())).unwrap();
    let desk = desk_with_modules(manifest, &[audit()]);
    desk.runtime.start();
    assert_eq!(module_window(&desk).app.as_str(), "acme.audit");
}

#[test]
fn a_module_joins_fdc3_as_itself_and_apps_never_see_its_window() {
    let (desk, audit) = signed_in();
    desk.runtime.fdc3_connect(&audit, || {}).unwrap();
    desk.post(&audit, "getInfoRequest", &json!({}));
    let (_, info) = desk.one_sent();
    let caller = &info["payload"]["implementationMetadata"]["appMetadata"];
    assert_eq!(caller["appId"], "acme.audit");
    let dock = desk.open("dock");
    let windows = desk.call(&dock, Command::ListWindows, &json!({})).ok();
    let windows = windows.as_array().unwrap().iter();
    let ids: Vec<&Value> = windows.map(|window| &window["instanceId"]).collect();
    assert!(!ids.contains(&&json!(audit.to_string())), "{ids:?}");
}

#[test]
fn a_module_calls_with_its_own_permissions() {
    let (desk, audit) = signed_in();
    let module = Caller::Module(audit);
    let me = desk
        .call_as(&module, Command::CurrentModule, &json!({}))
        .ok();
    let described = json!({ "id": "acme.audit", "version": "1.2.0", "title": "Audit log" });
    assert_eq!(me, described);
    let apps = desk.call_as(&module, Command::ListApps, &json!({})).ok();
    assert_eq!(apps[0]["appId"], "blotter");
    let refused = |command, args| desk.call_as(&module, command, &args).error();
    let needs = "module `acme.audit` needs the `auth.signOut` permission in its qordia-module.json";
    assert_eq!(
        refused(Command::SignOut, json!({})),
        (ErrorCode::PermissionDenied, needs.to_owned())
    );
    let token = refused(Command::GetToken, json!({ "scopes": [] })).1;
    assert_eq!(token, "`get_token` is for apps, not modules");
    let state = refused(Command::GetState, json!({ "key": "seen" })).1;
    assert_eq!(state, "`get_state` is for apps, not modules");
    let user = refused(Command::GetUser, json!({})).1;
    assert_eq!(user, "`get_user` is for apps, not modules");
    let dock = desk.open("dock");
    let app = desk.call(&dock, Command::ShowWindow, &json!({ "shown": true }));
    assert_eq!(app.error().1, "`show_window` is for modules, not apps");
    let app = desk.call(&dock, Command::CurrentModule, &json!({}));
    assert_eq!(app.ok(), Value::Null);
}

#[test]
fn a_module_hears_of_the_windows_it_may_control_and_of_the_session() {
    let (desk, audit) = signed_in();
    desk.open("blotter");
    let heard = |events: Vec<(Value, Vec<InstanceId>)>| {
        let heard = events
            .into_iter()
            .filter(|(_, audience)| audience.contains(&audit));
        heard
            .map(|(event, _)| event["type"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(heard(desk.events.take()), ["app.launched"]);
    sign_in_page(&desk, Command::SignOut);
    assert_eq!(heard(desk.events.take()), ["session.changed"]);
}

#[test]
fn a_module_window_hides_when_its_module_or_the_user_closes_it() {
    let (desk, audit) = signed_in();
    desk.host.take();
    let module = Caller::Module(audit.clone());
    desk.call_as(&module, Command::CloseWindow, &json!({})).ok();
    assert_eq!(desk.host.take(), [Request::Show(audit.clone(), false)]);

    desk.call_as(&module, Command::ShowWindow, &json!({ "shown": true }))
        .ok();
    desk.host.take();
    let closed = HostEvent::CloseRequested(audit.clone());
    desk.runtime.on_host_event(&closed).unwrap();
    assert_eq!(desk.host.take(), [Request::Show(audit.clone(), false)]);
    // Nor does it show again when the desk comes back from a lock.
    desk.idle();
    desk.come_back();
    assert!(!desk.host.take().contains(&Request::Show(audit, true)));
}

#[test]
fn a_module_places_its_own_window_on_the_monitors_there_are() {
    let (desk, audit) = signed_in();
    desk.host.take();
    let module = Caller::Module(audit.clone());
    let monitors = desk.call_as(&module, Command::ListMonitors, &json!({}));
    let area = json!({ "x": 0, "y": 0, "width": 1920, "height": 1080 });
    let main = json!({ "name": "main", "area": area, "work": area, "dpi": 96 });
    assert_eq!(monitors.ok(), json!([main]));
    // As the window system reads its logical positions once it is on a monitor at 150%.
    let corner = Corner {
        x: 0,
        y: 0,
        dpi: 144,
    };
    let moved = HostEvent::Moved {
        instance: audit.clone(),
        corner,
    };
    desk.runtime.on_host_event(&moved).unwrap();
    let monitors = desk.call_as(&module, Command::ListMonitors, &json!({}));
    assert_eq!(monitors.ok()[0]["work"]["width"], 1280);

    let to = json!({ "position": { "x": 770, "y": 370 } });
    desk.call_as(&module, Command::MoveWindow, &to).ok();
    // As small as a bar, which no app's window may be.
    let bar = json!({ "size": { "width": 1280, "height": 40 } });
    desk.call_as(&module, Command::ResizeWindow, &bar).ok();
    let placed = [
        Request::Move(audit.clone(), Spot::Position(Position { x: 770, y: 370 })),
        Request::Resize(audit, Size::of(Kind::Module, 1280, 40).unwrap()),
    ];
    assert_eq!(desk.host.take(), placed);
}

#[test]
fn a_new_session_gets_module_windows_of_its_own() {
    let (desk, audit) = signed_in();
    sign_in_page(&desk, Command::SignOut);
    desk.host.take();
    sign_in(&desk);
    let requests = desk.host.take();
    assert!(
        requests.contains(&Request::Close(audit.clone())),
        "{requests:?}"
    );
    assert_ne!(module_open(&requests).unwrap().instance, audit);
}

/// A desk where alice has signed in, with the module `acme.audit`. Every window has opened but
/// the module's.
fn module_opening() -> (Desk, InstanceId) {
    let desk = desk_with_modules(manifest_with_sign_in(), &[audit()]);
    desk.runtime.start();
    sign_in(&desk);
    let requests = desk.host.take();
    let audit = module_open(&requests).unwrap().instance.clone();
    for request in requests {
        match request {
            Request::Open(spec) if spec.instance != audit => desk.opened(&spec.instance),
            _ => {}
        }
    }
    (desk, audit)
}

#[test]
fn a_module_whose_window_fails_to_open_stays_down() {
    let (desk, audit) = module_opening();
    let failed = HostEvent::OpenFailed {
        instance: audit.clone(),
        reason: HostError::Failed("the GPU went away".to_owned()),
    };
    desk.runtime.on_host_event(&failed).unwrap();
    let module = Caller::Module(audit);
    let gone = desk.call_as(&module, Command::ShowWindow, &json!({ "shown": true }));
    assert_eq!(gone.error().0, ErrorCode::NotFound);
}

#[test]
fn a_module_window_that_opens_after_sign_out_closes() {
    let (desk, audit) = module_opening();
    sign_in_page(&desk, Command::SignOut);
    desk.wait(Duration::from_secs(1));
    assert!(desk.host.take().contains(&Request::Close(audit.clone())));
    desk.opened(&audit);
    assert_eq!(desk.host.take(), [Request::Close(audit)]);
}

#[test]
fn a_module_window_shows_when_asked_hides_while_locked_and_closes_after_sign_out() {
    let (desk, audit) = signed_in();
    desk.host.take();
    let module = Caller::Module(audit.clone());
    let quietly = json!({ "shown": true });
    desk.call_as(&module, Command::ShowWindow, &quietly).ok();
    assert_eq!(desk.host.take(), [Request::Show(audit.clone(), true)]);
    let show = json!({ "shown": true, "focus": true });
    desk.call_as(&module, Command::ShowWindow, &show).ok();
    let shown = [
        Request::Show(audit.clone(), true),
        Request::Focus(audit.clone()),
    ];
    assert_eq!(desk.host.take(), shown);

    desk.idle();
    let hidden = [
        Request::ShowApps(false),
        Request::Show(audit.clone(), false),
        Request::ShowSignIn(true),
    ];
    assert_eq!(desk.host.take(), hidden);
    desk.come_back();
    let back = [
        Request::ShowApps(true),
        Request::Show(audit.clone(), true),
        Request::ShowSignIn(false),
    ];
    assert_eq!(desk.host.take(), back);

    sign_in_page(&desk, Command::SignOut);
    desk.host.take();
    desk.wait(Duration::from_secs(1));
    assert!(desk.serve().contains(&Request::Close(audit)));
}

#[test]
fn modules_load_from_a_folder_a_package_the_runtime_and_a_url_and_the_rest_are_left_out() {
    let root = tempfile::tempdir().unwrap();
    let write = |at: &str, id: &str, engine: &str| {
        let folder = root.path().join(at);
        std::fs::create_dir_all(&folder).unwrap();
        let module = json!({"id": id, "version": "1.0.0", "engine": engine, "title": id,
            "main": "index.js"});
        std::fs::write(folder.join("qordia-module.json"), module.to_string()).unwrap();
    };
    write("desk/modules/audit", "acme.audit", "^0.4.0");
    write("node_modules/@acme/dock", "acme.dock", "*");
    // A package installed beside the desk comes before the runtime's own.
    write("runtime/@acme/dock", "acme.old-dock", "*");
    write("runtime/@acme/clock", "acme.clock", "*");
    write("desk/modules/next", "acme.next", "^0.5.0");
    let desk = json!({"platform": {"id": "d", "name": "D"}, "apps": [], "modules": [
        {"source": "./modules/audit"}, {"source": "@acme/dock"}, {"source": "@acme/clock"},
        {"source": "@acme/missing"},
        {"source": "https://modules.acme.example/tools/", "permissions": []}, {"source": "./modules/next"}]});
    let location = Url::from_file_path(root.path().join("desk/qordia.json")).unwrap();
    let manifest = qordia_manifest::parse(desk.to_string().as_bytes(), &location).unwrap();
    let tools = json!({"id": "acme.tools", "version": "1.0.0", "engine": "*", "title": "Tools",
        "main": "index.js"});
    let served = CannedFetch(Ok(Fetched {
        url: Url::parse("https://modules.acme.example/tools/qordia-module.json").unwrap(),
        body: tools.to_string().into_bytes(),
    }));

    let own = root.path().join("runtime");
    let (registry, left_out) = now(load_modules(
        &manifest,
        &Version::new(0, 4, 1),
        &served,
        Some(&own),
    ));
    let ids = registry.modules().iter().map(|l| l.module.id.to_string());
    assert_eq!(
        ids.collect::<Vec<_>>(),
        ["acme.audit", "acme.dock", "acme.clock", "acme.tools"]
    );
    assert_eq!(left_out.len(), 2, "{left_out:?}");
    assert!(left_out[0].contains("`@acme/missing` is not in a node_modules folder"));
    assert!(left_out[1].contains("acme.next"), "{left_out:?}");
}
