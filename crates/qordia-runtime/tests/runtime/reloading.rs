//! A desk started with `--dev` loads a module's window again once the module changes on disk.

use std::path::Path;
use std::sync::Arc;

use qordia_core::InstanceId;
use qordia_windows::fakes::Request;
use serde_json::json;

use qordia_auth::fakes::MemorySecrets;

use crate::edges::{asked, left, reserve, show, strip};
use crate::inspecting::{activity, inspect, once};
use crate::loading::{listing, load_listed, unmanaged};
use crate::support::{Desk, desk_with, no_fetch, sign_in_settings, signed_in_on};

fn clock_manifest(title: &str) -> String {
    let manifest = json!({"id": "acme.clock", "version": "1.0.0", "engine": "*", "title": title,
        "main": "index.js", "permissions": ["desk.inspect", "screen.reserve"]});
    manifest.to_string()
}

/// Writes `text` to `file` in the module's folder in `root`.
fn write(root: &Path, file: &str, text: &str) {
    std::fs::write(root.join("clock").join(file), text).unwrap();
}

/// A desk in `root` that lists the module in `root/clock`, where users sign in, started with
/// `--dev` when `dev` is set and signed in: the desk, and the module's window.
fn clock_desk(root: &Path, dev: bool) -> (Desk, InstanceId) {
    std::fs::create_dir(root.join("clock")).unwrap();
    write(root, "qordia-module.json", &clock_manifest("Clock"));
    write(root, "index.js", "export default {};");
    let mut desk = listing(&json!([{ "source": "./clock" }]));
    desk["auth"] = sign_in_settings();
    let at = root.join("qordia.json");
    let (manifest, registry, left_out) = load_listed(
        &at,
        &desk,
        &no_fetch(),
        None,
        false,
        &unmanaged(),
        &MemorySecrets::default(),
    );
    assert_eq!(left_out, [] as [String; 0]);
    let mut desk = desk_with(manifest, registry, Arc::default(), None);
    desk.runtime = desk.runtime.with_dev(dev);
    let opened = signed_in_on(&desk);
    let [clock] = &opened[..] else {
        panic!("{opened:?}")
    };
    let clock = clock.instance.clone();
    (desk, clock)
}

/// What the desk asks of the module's window as it ticks once: to hide it and load it again.
fn reloads(desk: &Desk) -> Vec<Request> {
    desk.runtime.tick();
    let requests = desk.host.take().into_iter();
    let asked = requests.filter(|r| matches!(r, Request::Show(_, false) | Request::Reload(_)));
    asked.collect()
}

#[test]
fn a_dev_desk_reloads_a_module_hidden_once_its_script_has_changed_and_settled() {
    let root = tempfile::tempdir().unwrap();
    let (desk, clock) = clock_desk(root.path(), true);
    assert_eq!(reloads(&desk), []);
    write(root.path(), "index.js", "export default { ticks: true };");
    assert_eq!(reloads(&desk), [], "not while it may still be written");
    let reloaded = vec![
        Request::Show(clock.clone(), false),
        Request::Reload(clock.clone()),
    ];
    assert_eq!(reloads(&desk), reloaded);

    let renamed = clock_manifest("A clock");
    write(root.path(), "qordia-module.json", &renamed);
    assert_eq!((reloads(&desk), reloads(&desk)), (vec![], vec![]));
    let restart = "acme.clock: its manifest applies once the desk starts again";
    let noted = [
        once("module.reloaded", "acme.clock"),
        once("module.changed", restart),
    ];
    let activity = activity(&inspect(&desk, &clock).ok());
    assert!(activity.ends_with(&noted), "{activity:?}");
}

#[test]
fn a_change_made_while_the_desk_is_locked_reloads_once_the_user_is_back() {
    let root = tempfile::tempdir().unwrap();
    let (desk, clock) = clock_desk(root.path(), true);
    desk.idle();
    write(root.path(), "index.js", "export default { ticks: true };");
    assert_eq!((reloads(&desk), reloads(&desk)), (vec![], vec![]));
    desk.come_back();
    assert_eq!(reloads(&desk), []);
    let reloaded = vec![Request::Show(clock.clone(), false), Request::Reload(clock)];
    assert_eq!(reloads(&desk), reloaded);
}

#[test]
fn a_desk_not_started_with_dev_reloads_nothing() {
    let root = tempfile::tempdir().unwrap();
    let (desk, _) = clock_desk(root.path(), false);
    write(root.path(), "index.js", "export default { ticks: true };");
    assert_eq!((reloads(&desk), reloads(&desk)), (vec![], vec![]));
}

#[test]
fn a_reloaded_module_window_gives_its_strip_back_till_its_new_page_asks() {
    let root = tempfile::tempdir().unwrap();
    let (desk, clock) = clock_desk(root.path(), true);
    reserve(&desk, &clock, Some(&left()));
    show(&desk, &clock, true);
    // The monitors settle, so the window keeps its strip again only as they change.
    desk.runtime.tick();
    desk.runtime.tick();
    desk.host.take();
    write(root.path(), "index.js", "export default { ticks: true };");
    assert_eq!(reloads(&desk), []);
    desk.runtime.tick();
    let hidden = Request::Show(clock.clone(), false);
    assert_eq!(
        asked(&desk),
        [hidden, Request::Reserve(clock.clone(), None)]
    );
    desk.runtime.page_left(&clock);
    show(&desk, &clock, true);
    assert_eq!(asked(&desk), [Request::Show(clock.clone(), true)]);
    reserve(&desk, &clock, Some(&left()));
    assert_eq!(asked(&desk), [Request::Reserve(clock, Some(strip()))]);
}
