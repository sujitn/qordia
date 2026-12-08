//! Intent choices: the first module granted `intents.resolve` asks the user, once its page
//! listens, and each raising window waits for at most one choice.

use core::time::Duration;
use std::sync::Arc;

use qordia_core::{AppId, InstanceId};
use qordia_manifest::Manifest;
use qordia_modules::Registry;
use qordia_modules::fakes::listed;
use qordia_permissions::Command;
use qordia_runtime::{Caller, load_manifest};
use qordia_types::ErrorCode;
use qordia_windows::HostEvent;
use qordia_windows::fakes::Request;
use semver::Version;
use serde_json::{Value, json};
use url::Url;

pub(crate) use crate::support::Answered;
use crate::support::{
    Desk, desk_with, fixture, manifest_with_sign_in, no_fetch, now, signed_in_on,
};

/// A module that answers the desk's intent choices.
pub(crate) fn resolver(id: &str) -> Value {
    json!({"id": id, "version": "1.0.0", "engine": "*", "title": "Resolver", "main": "index.js",
        "permissions": ["intents.resolve"]})
}

/// The desk of `manifest`, with a module for each manifest in `modules`, none of them left out.
pub(crate) fn desk_with_modules(manifest: Manifest, modules: &[Value]) -> Desk {
    let registry = registry_of(&manifest, modules);
    desk_with(manifest, registry, Arc::default(), None)
}

/// The registry of a module for each manifest in `modules`, none of them left out, on the desk
/// of `manifest`.
pub(crate) fn registry_of(manifest: &Manifest, modules: &[Value]) -> Registry {
    let listed = modules.iter().map(|module| {
        let id = module["id"].as_str().unwrap();
        let at = format!("file:///desk/modules/{id}/qordia-module.json");
        let at = Url::parse(&at).unwrap();
        listed(qordia_modules::parse(module.to_string().as_bytes(), &at).unwrap())
    });
    let apps: Vec<AppId> = manifest.apps().iter().map(|app| app.id.clone()).collect();
    let (registry, problems) = Registry::build(listed.collect(), &apps, &Version::new(0, 1, 0));
    assert!(
        problems.iter().all(|problem| !problem.left_out),
        "{problems:?}"
    );
    registry
}

/// A desk with `modules`, where alice has signed in: the instances of its windows, by app or
/// module id.
pub(crate) fn signed_in_with(modules: &[Value]) -> (Desk, Vec<(String, InstanceId)>) {
    let desk = desk_with_modules(manifest_with_sign_in(), modules);
    let opened = signed_in_on(&desk).into_iter();
    let opened = opened.map(|spec| (spec.app.to_string(), spec.instance));
    (desk, opened.collect())
}

/// A started desk with `modules`: the instances of its windows, by app or module id.
pub(crate) fn started(modules: &[Value]) -> (Desk, Vec<(String, InstanceId)>) {
    start(desk_of(modules))
}

/// The desk of the fixture `qordia.json` with `modules`, not yet started.
pub(crate) fn desk_of(modules: &[Value]) -> Desk {
    let manifest = now(load_manifest(&fixture("qordia.json"), &no_fetch())).unwrap();
    desk_with_modules(manifest, modules)
}

/// Starts `desk`: the instances of its windows, by app or module id.
pub(crate) fn start(desk: Desk) -> (Desk, Vec<(String, InstanceId)>) {
    desk.runtime.start();
    let opened = desk
        .serve()
        .into_iter()
        .filter_map(|request| match request {
            Request::Open(spec) => Some((spec.app.to_string(), spec.instance)),
            _ => None,
        });
    let opened = opened.collect();
    desk.events.take();
    (desk, opened)
}

/// The window of `id` in `opened`.
pub(crate) fn window(opened: &[(String, InstanceId)], id: &str) -> InstanceId {
    let found = opened.iter().find(|(app, _)| app == id);
    found.unwrap().1.clone()
}

/// A started desk whose resolver module listens: the resolver's window, the blotter's and the
/// chart's.
pub(crate) fn resolving() -> (Desk, [InstanceId; 3]) {
    let (desk, opened) = started(&[resolver("acme.resolver")]);
    let resolver = window(&opened, "acme.resolver");
    assert!(listen(&desk, &resolver, true).ok().is_null());
    let windows = [
        resolver,
        window(&opened, "blotter"),
        window(&opened, "chart"),
    ];
    (desk, windows)
}

pub(crate) fn listen(desk: &Desk, resolver: &InstanceId, listening: bool) -> Answered {
    listen_with(desk, resolver, Command::ListenChoices, listening)
}

/// The module of `window` starts or stops listening with `command`.
pub(crate) fn listen_with(
    desk: &Desk,
    window: &InstanceId,
    command: Command,
    listening: bool,
) -> Answered {
    let caller = Caller::Module(window.clone());
    desk.call_as(&caller, command, &json!({ "listening": listening }))
}

/// `from` raises `ViewChart`, which a new chart or ladder could handle.
pub(crate) fn raise(desk: &Desk, from: &InstanceId) -> Answered {
    let apps = [json!({ "appId": "chart" }), json!({ "appId": "ladder" })];
    let options = json!([{ "intent": { "name": "ViewChart" }, "apps": apps }]);
    desk.call(
        from,
        Command::Fdc3ChooseIntent,
        &json!({ "appIntents": options }),
    )
}

/// The events since the last look, with whom they went to.
pub(crate) fn heard(desk: &Desk) -> Vec<(Value, Vec<InstanceId>)> {
    desk.events.take()
}

/// The number of the one choice the resolver was asked since the last look.
pub(crate) fn asked(desk: &Desk, resolver: &InstanceId) -> u64 {
    let heard = heard(desk);
    assert_eq!(heard.len(), 1, "{heard:?}");
    let (event, to) = &heard[0];
    assert_eq!(
        (&event["type"], to.as_slice()),
        (&json!("choice.requested"), [resolver.clone()].as_slice())
    );
    event["id"].as_u64().unwrap()
}

pub(crate) fn answer(
    desk: &Desk,
    resolver: &InstanceId,
    id: u64,
    index: Option<usize>,
) -> Answered {
    let caller = Caller::Module(resolver.clone());
    desk.call_as(
        &caller,
        Command::AnswerChoice,
        &json!({ "id": id, "index": index }),
    )
}

/// The events since the last look that went to `window` alone.
pub(crate) fn heard_by(desk: &Desk, window: &InstanceId) -> Vec<Value> {
    let heard = heard(desk).into_iter();
    let to_window = heard.filter(|(_, to)| to.as_slice() == core::slice::from_ref(window));
    to_window.map(|(event, _)| event).collect()
}

#[test]
fn a_pick_reaches_the_raiser_once() {
    let (desk, [resolver, blotter, _]) = resolving();
    let raised = raise(&desk, &blotter);
    let id = asked(&desk, &resolver);
    assert!(raised.is_waiting());
    assert!(answer(&desk, &resolver, id, Some(1)).ok().is_null());
    let ladder = json!({ "intent": "ViewChart", "appId": { "appId": "ladder" } });
    assert_eq!(raised.ok(), ladder);
    assert!(
        answer(&desk, &resolver, id, Some(0)).ok().is_null(),
        "dropped"
    );
    assert_eq!(raised.ok(), ladder);

    let cancelled_by_user = raise(&desk, &blotter);
    let id = asked(&desk, &resolver);
    answer(&desk, &resolver, id, None);
    assert!(cancelled_by_user.ok().is_null());
}

#[test]
fn a_newer_raise_cancels_only_its_own_windows_older_choice() {
    let (desk, [resolver, blotter, chart]) = resolving();
    let first = raise(&desk, &blotter);
    let first_id = asked(&desk, &resolver);
    let other = raise(&desk, &chart);
    let other_id = asked(&desk, &resolver);
    let second = raise(&desk, &blotter);
    assert!(first.ok().is_null());
    let heard = heard(&desk);
    let types: Vec<_> = heard.iter().map(|(e, _)| (&e["type"], &e["id"])).collect();
    let second_id = first_id + 2;
    let expected = [
        (&json!("choice.cancelled"), &json!(first_id)),
        (&json!("choice.requested"), &json!(second_id)),
    ];
    assert_eq!(types, expected);
    answer(&desk, &resolver, first_id, Some(0));
    assert!(second.is_waiting(), "a stale answer goes nowhere");
    assert!(other.is_waiting());
    answer(&desk, &resolver, other_id, Some(0));
    assert_eq!(other.ok()["appId"]["appId"], "chart");
}

#[test]
fn a_choice_ends_when_its_raisers_page_goes_or_the_user_closes_the_resolver() {
    let (desk, [resolver, blotter, chart]) = resolving();
    let reloaded = raise(&desk, &blotter);
    let id = asked(&desk, &resolver);
    desk.runtime.page_left(&blotter);
    assert!(reloaded.ok().is_null());
    assert_eq!(
        heard_by(&desk, &resolver),
        [json!({ "type": "choice.cancelled", "id": id })]
    );

    let closed = raise(&desk, &chart);
    asked(&desk, &resolver);
    desk.runtime
        .on_host_event(&HostEvent::Closed(chart))
        .unwrap();
    assert!(closed.ok().is_null());

    let both = [raise(&desk, &blotter), raise(&desk, &desk.open("chart"))];
    let close = HostEvent::CloseRequested(resolver.clone());
    desk.runtime.on_host_event(&close).unwrap();
    assert!(both.iter().all(|raised| raised.ok().is_null()));
    let heard = heard_by(&desk, &resolver);
    let cancels = heard.iter().filter(|e| e["type"] == "choice.cancelled");
    assert_eq!(
        cancels.count(),
        3,
        "the chart's, and the two the user closed: {heard:?}"
    );
}

#[test]
fn a_choice_waits_a_while_for_the_resolver_to_listen() {
    let (desk, opened) = started(&[resolver("acme.resolver")]);
    let (resolver, blotter) = (window(&opened, "acme.resolver"), window(&opened, "blotter"));
    let raised = raise(&desk, &blotter);
    assert_eq!(heard(&desk), []);
    listen(&desk, &resolver, true);
    let id = asked(&desk, &resolver);
    listen(&desk, &resolver, false);
    assert!(raised.ok().is_null(), "it stopped asking");
    let ended = json!({ "type": "choice.cancelled", "id": id });
    assert_eq!(heard_by(&desk, &resolver), [ended]);

    let late = raise(&desk, &blotter);
    desk.wait(Duration::from_secs(9));
    assert!(late.is_waiting());
    desk.wait(Duration::from_secs(1));
    assert!(late.ok().is_null());
    listen(&desk, &resolver, true);
    assert_eq!(heard(&desk), []);
}

#[test]
fn without_a_resolver_module_a_choice_is_cancelled_at_once() {
    let (desk, opened) = started(&[]);
    let raised = raise(&desk, &window(&opened, "blotter"));
    assert!(raised.ok().is_null());
    assert_eq!(heard(&desk), []);
}

#[test]
fn only_the_first_module_granted_intents_resolve_asks_the_user() {
    let (desk, opened) = started(&[resolver("acme.first"), resolver("acme.second")]);
    let second = window(&opened, "acme.second");
    let refused = listen(&desk, &second, true).error();
    let message =
        "only module `acme.first`, the first granted `intents.resolve`, uses it on this desk"
            .to_owned();
    assert_eq!(refused, (ErrorCode::PermissionDenied, message.clone()));
    let answered = answer(&desk, &second, 0, None).error();
    assert_eq!(answered, (ErrorCode::PermissionDenied, message));
    let blotter = window(&opened, "blotter");
    let caller = Caller::App(blotter);
    let app = desk.call_as(
        &caller,
        Command::AnswerChoice,
        &json!({ "id": 1, "index": 0 }),
    );
    assert_eq!(app.error().0, ErrorCode::PermissionDenied);
}
