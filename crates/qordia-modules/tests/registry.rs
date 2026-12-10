//! `Registry::build`: modules accepted or refused, and their contributions merged in the desk's
//! order.
#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use qordia_core::{AppId, Limit};
use qordia_manifest::{Hotkey, ModuleSource, Permission};
use qordia_modules::{InterceptionPoint, Listed, ModuleId, Problem, Registry, fakes, parse};
use semver::Version;
use serde_json::{Value, json};
use url::Url;

fn runtime() -> Version {
    Version::new(0, 4, 1)
}

/// A module `id` whose manifest has `extra` fields, listed with no ceiling or settings.
fn listed(id: &str, extra: &Value) -> Listed {
    let mut manifest =
        json!({"id": id, "version": "1.0.0", "engine": "^0.4.0", "title": id, "main": "index.js"});
    let fields = manifest.as_object_mut().unwrap();
    fields.extend(extra.as_object().unwrap().clone());
    let at = Url::parse(&format!("file:///C:/desk/modules/{id}/qordia-module.json")).unwrap();
    fakes::listed(parse(manifest.to_string().as_bytes(), &at).unwrap())
}

fn build(listed: Vec<Listed>) -> (Registry, Vec<String>) {
    let apps = ["blotter", "chart@acme.example"].map(|app| AppId::parse(app).unwrap());
    let (registry, problems) = Registry::build(listed, &apps, &runtime());
    (registry, problems.iter().map(Problem::to_string).collect())
}

fn ids(registry: &Registry) -> Vec<&str> {
    registry
        .modules()
        .iter()
        .map(|m| m.module.id.as_str())
        .collect()
}

fn id(raw: &str) -> ModuleId {
    ModuleId::parse(raw).unwrap()
}

/// The desk's keys for commands, by command id.
fn desk_keys(keys: &[(&str, &str)]) -> BTreeMap<String, Hotkey> {
    let parse = |key| Hotkey::parse(key, "hotkeys").unwrap();
    keys.iter()
        .map(|(command, key)| ((*command).to_owned(), parse(key)))
        .collect()
}

fn commands(list: &[(&str, Option<&str>)], prefix: &str) -> Value {
    let each: Vec<Value> = list
        .iter()
        .map(|(name, hotkey)| json!({"id": format!("{prefix}.{name}"), "title": name, "hotkey": hotkey}))
        .collect();
    json!({"contributes": {"commands": each}})
}

#[test]
fn modules_the_desk_cannot_run_are_refused() {
    let newer = listed("acme.newer", &json!({"engine": "^0.5.0"}));
    let (registry, problems) = build(vec![
        listed("acme.audit", &json!({})),
        newer,
        listed("acme.audit", &json!({})),
        listed("acme-audit", &json!({})),
        listed("acme", &json!({})),
        listed("acme.audit.extra", &json!({})),
        listed("blotter", &json!({})),
        listed("chart", &json!({})),
    ]);
    assert_eq!(ids(&registry), ["acme.audit"]);
    let clash = |id: &str| {
        format!(
            "module `{id}`: its id clashes with module `acme.audit`'s: they share a key, or one starts the other\n  fix: list only one of them, or rename one"
        )
    };
    assert_eq!(
        problems,
        [
            "module `acme.newer`: it needs Qordia ^0.5.0, and this runtime is 0.4.1\n  fix: use a version of the module made for this runtime".to_owned(),
            clash("acme.audit"),
            clash("acme-audit"),
            clash("acme"),
            clash("acme.audit.extra"),
            "module `blotter`: the app `blotter` has the same id, or the same id before its `@`\n  fix: rename the module or the app".to_owned(),
            "module `chart`: the app `chart@acme.example` has the same id, or the same id before its `@`\n  fix: rename the module or the app".to_owned(),
        ]
    );
}

#[test]
fn only_a_refusal_leaves_a_module_out() {
    let resolves = json!({"permissions": ["intents.resolve"]});
    let (one, two) = (listed("acme.one", &resolves), listed("acme.two", &resolves));
    let newer = listed("acme.newer", &json!({"engine": "^0.5.0"}));
    let (_, problems) = Registry::build(vec![newer, one, two], &[], &runtime());
    let refused = Some(ModuleSource::Package("acme.newer".into()));
    let left_out: Vec<Option<ModuleSource>> = problems.into_iter().map(|p| p.left_out).collect();
    assert_eq!(left_out, [refused, None]);
}

#[test]
fn a_pre_release_runtime_runs_the_modules_of_its_release() {
    let beta = Version::parse("0.4.1-beta.1").unwrap();
    let (registry, problems) = Registry::build(vec![listed("acme.audit", &json!({}))], &[], &beta);
    assert_eq!((ids(&registry), problems), (vec!["acme.audit"], vec![]));
}

#[test]
fn modules_get_what_they_ask_for_within_the_desks_ceiling() {
    let asks = json!({"permissions": ["apps.launch", "windows.manage", "intents.resolve"]});
    let mut ceiled = listed("acme.ceiled", &asks);
    let ceiling = [Permission::AppsLaunch, Permission::ChannelsManage]
        .into_iter()
        .collect();
    ceiled.entry.permissions = Some(ceiling);
    let mut nothing = listed("acme.nothing", &asks);
    nothing.entry.permissions = Some(BTreeSet::new());
    let (registry, problems) = build(vec![ceiled, nothing, listed("acme.free", &asks)]);
    assert_eq!(problems, Vec::<String>::new());
    let granted = |raw| registry.module(&id(raw)).unwrap().granted.clone();
    assert_eq!(
        granted("acme.ceiled"),
        [Permission::AppsLaunch].into_iter().collect()
    );
    assert!(granted("acme.nothing").is_empty());
    assert_eq!(granted("acme.free").len(), 3);
    // The ceiling took `intents.resolve` from the first two, so the third resolves intents.
    assert_eq!(registry.resolver(), Some(&id("acme.free")));
}

#[test]
fn only_the_first_module_granted_a_role_has_it() {
    let resolves = json!({"permissions": ["intents.resolve", "notifications.manage"]});
    let (registry, problems) = build(vec![
        listed("acme.one", &resolves),
        listed("acme.two", &resolves),
    ]);
    assert_eq!(ids(&registry), ["acme.one", "acme.two"]);
    assert_eq!(registry.resolver(), Some(&id("acme.one")));
    assert_eq!(registry.notification_center(), Some(&id("acme.one")));
    assert_eq!(problems.len(), 2);
    assert!(
        problems[0].starts_with("module `acme.two`: `acme.one` has `intents.resolve` too"),
        "{}",
        problems[0]
    );
    let (none, _) = build(vec![listed("acme.one", &json!({}))]);
    assert_eq!(none.resolver(), None);
}

#[test]
fn the_desk_sets_keys_and_earlier_commands_keep_theirs() {
    let mut first = listed(
        "acme.one",
        &commands(
            &[("open", Some("CmdOrCtrl+K")), ("other", None)],
            "acme.one",
        ),
    );
    first.entry.hotkeys = desk_keys(&[("acme.one.other", "Alt+O"), ("acme.one.gone", "Alt+G")]);
    let mut second = listed(
        "acme.two",
        &commands(
            &[("find", Some("Ctrl+K")), ("mine", Some("Alt+B"))],
            "acme.two",
        ),
    );
    second.entry.hotkeys = desk_keys(&[("acme.two.mine", "Alt+M")]);
    let (registry, problems) = build(vec![first, second]);
    let key = |command: &str| {
        registry
            .command(command)
            .unwrap()
            .item
            .hotkey
            .as_ref()
            .map(ToString::to_string)
    };
    assert_eq!(key("acme.one.open").as_deref(), Some("CmdOrCtrl+K"));
    assert_eq!(key("acme.one.other").as_deref(), Some("Alt+O"));
    assert_eq!(key("acme.two.find"), None);
    assert_eq!(
        key("acme.two.mine").as_deref(),
        Some("Alt+M"),
        "the desk's key replaces its own"
    );
    assert_eq!(
        problems,
        [
            "module `acme.one`: it has no command `acme.one.gone` for the desk's hotkey\n  fix: use the id of one of its commands",
            "module `acme.two`: `Ctrl+K` for `acme.two.find` is already the key of `acme.one.open`\n  fix: set another key for `acme.two.find` in the desk's `hotkeys` for the module",
        ]
    );
    let ids: Vec<&str> = registry
        .commands()
        .iter()
        .map(|c| c.item.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "acme.one.open",
            "acme.one.other",
            "acme.two.find",
            "acme.two.mine"
        ]
    );
}

#[test]
fn dock_items_go_by_order_then_desk_order_and_need_a_command() {
    let item = |name: &str, command: &str, order: i64| json!({"id": name, "title": name, "command": command, "order": order});
    let launcher = json!({"contributes": {
        "commands": [{"id": "qordia.launcher.show", "title": "Open"}],
        "dockItems": [item("qordia.launcher.dock", "qordia.launcher.show", 0)]
    }});
    let audit = json!({"contributes": {"dockItems": [
        item("acme.audit.late", "qordia.launcher.show", 9),
        item("acme.audit.early", "qordia.launcher.show", -1),
        item("acme.audit.tie", "qordia.launcher.show", 0),
        item("acme.audit.lost", "acme.audit.nothing", 0)
    ]}});
    let (registry, problems) = build(vec![
        listed("qordia.launcher", &launcher),
        listed("acme.audit", &audit),
    ]);
    let order: Vec<&str> = registry
        .dock_items()
        .iter()
        .map(|d| d.item.id.as_str())
        .collect();
    assert_eq!(
        order,
        [
            "acme.audit.early",
            "qordia.launcher.dock",
            "acme.audit.tie",
            "acme.audit.late"
        ]
    );
    assert_eq!(problems.len(), 1);
    assert!(
        problems[0].contains("runs `acme.audit.nothing`, which no module of the desk contributes")
    );
}

#[test]
fn settings_come_from_the_user_then_the_desk_then_the_default() {
    let declares = json!({"contributes": {"settings": {
        "seconds": {"type": "integer", "default": 5, "minimum": 1},
        "position": {"type": "string", "default": "top", "enum": ["top", "left"]}
    }}});
    let mut module = listed("acme.toasts", &declares);
    module.entry.settings = serde_json::Map::from_iter([
        ("seconds".to_owned(), json!(8)),
        ("position".to_owned(), json!("bottom")),
        ("colour".to_owned(), json!("red")),
    ]);
    let (registry, problems) = build(vec![module]);
    assert_eq!(problems.len(), 2);
    // By setting name.
    assert!(problems[0].contains("it has no setting `colour`"));
    let not_allowed = "setting `position`: the value is not one of those the setting allows";
    assert!(problems[1].contains(not_allowed));
    let toasts = id("acme.toasts");
    assert_eq!(registry.setting(&toasts, "seconds", None), Some(json!(8)));
    assert_eq!(
        registry.setting(&toasts, "seconds", Some(&json!(3))),
        Some(json!(3))
    );
    assert_eq!(
        registry.setting(&toasts, "seconds", Some(&json!(0))),
        Some(json!(8))
    );
    assert_eq!(
        registry.setting(&toasts, "position", None),
        Some(json!("top"))
    );
    assert_eq!(registry.setting(&toasts, "colour", None), None);
    assert_eq!(
        registry.check_setting(&toasts, "seconds", &json!(2)),
        Ok(())
    );
    assert!(
        registry
            .check_setting(&toasts, "seconds", &json!("2"))
            .is_err()
    );
    let unknown = registry.check_setting(&id("acme.none"), "seconds", &json!(2));
    assert_eq!(
        unknown,
        Err("module `acme.none` has no setting `seconds`".to_owned())
    );
}

#[test]
fn notification_actions_match_the_context_type() {
    let action = |name: &str, contexts: Value| json!({"id": name, "title": name, "intent": "ViewChart", "contexts": contexts});
    let charts = json!({"contributes": {"notificationActions": [
        action("acme.charts.view", json!(["fdc3.instrument"])),
        action("acme.charts.both", json!(["fdc3.contact", "fdc3.instrument"]))
    ]}});
    let people = json!({"contributes": {"notificationActions": [action("acme.people.call", json!(["fdc3.contact"]))]}});
    let (registry, _) = build(vec![
        listed("acme.charts", &charts),
        listed("acme.people", &people),
    ]);
    let found = |context| -> Vec<String> {
        registry
            .notification_actions(context)
            .map(|(_, a)| a.id.clone())
            .collect()
    };
    assert_eq!(
        found("fdc3.instrument"),
        ["acme.charts.view", "acme.charts.both"]
    );
    assert_eq!(
        found("fdc3.contact"),
        ["acme.charts.both", "acme.people.call"]
    );
    assert_eq!(found("fdc3.order"), Vec::<String>::new());
}

/// Modules `m0`, `m1`, ... each with one interceptor of the given order.
fn intercepting(orders: &[i64]) -> Vec<Listed> {
    orders
        .iter()
        .enumerate()
        .map(|(n, order)| {
            let interceptor =
                json!({"id": format!("acme.m{n}.watch"), "on": "fdc3.broadcast", "order": order});
            let manifest = json!({
                "permissions": ["broadcasts.intercept"],
                "contributes": {"interceptors": [interceptor]}
            });
            listed(&format!("acme.m{n}"), &manifest)
        })
        .collect()
}

#[test]
fn an_interceptor_past_a_full_chain_is_reported() {
    let max = Limit::InterceptorsPerChain.max();
    let (_, problems) = build(intercepting(&vec![0; max + 1]));
    let dropped = format!("module `acme.m{max}`: interceptor `acme.m{max}.watch` does not run");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with(&dropped), "{}", problems[0]);
}

#[test]
fn interceptors_need_their_permission() {
    let watch = json!({"interceptors": [{"id": "acme.spy.watch", "on": "fdc3.broadcast"}]});
    let asks = json!({"permissions": ["broadcasts.intercept"], "contributes": watch});
    let mut ceiled = listed("acme.spy", &asks);
    ceiled.entry.permissions = Some(BTreeSet::new());
    let watch = json!({"contributes": {"interceptors": [{"id": "acme.other.watch", "on": "fdc3.broadcast"}]}});
    let (registry, problems) = build(vec![listed("acme.other", &watch), ceiled]);
    assert_eq!(registry.interceptors(InterceptionPoint::Fdc3Broadcast), []);
    let refused = "its interceptors do not run without the `broadcasts.intercept` permission";
    assert_eq!(problems.len(), 2);
    assert!(problems.iter().all(|p| p.contains(refused)), "{problems:?}");
}

proptest! {
    #[test]
    fn interceptors_run_by_order_then_desk_order(orders in proptest::collection::vec(-3_i64..3, 0..12)) {
        let (registry, problems) = build(intercepting(&orders));
        let chain = registry.interceptors(InterceptionPoint::Fdc3Broadcast);
        let max = Limit::InterceptorsPerChain.max();
        prop_assert_eq!(chain.len(), orders.len().min(max));
        prop_assert_eq!(problems.len(), orders.len().saturating_sub(max));
        let position = |stop: &qordia_modules::Stop| -> (i64, usize) {
            let n: usize = stop.module.as_str().trim_start_matches("acme.m").parse().unwrap();
            (orders[n], n)
        };
        let keys: Vec<(i64, usize)> = chain.iter().map(position).collect();
        prop_assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        prop_assert!(keys.iter().all(|(_, n)| *n < max), "the first in the desk's order are kept");
    }

    #[test]
    fn no_two_commands_keep_overlapping_keys(keys in proptest::collection::vec(proptest::sample::select(vec!["Ctrl+K", "Meta+K", "CmdOrCtrl+K", "Alt+K", "Ctrl+J"]), 1..8)) {
        let list: Vec<(String, Option<&str>)> = keys.iter().enumerate().map(|(n, k)| (format!("c{n}"), Some(*k))).collect();
        let borrowed: Vec<(&str, Option<&str>)> = list.iter().map(|(n, k)| (n.as_str(), *k)).collect();
        let (registry, _) = build(vec![listed("acme.keys", &commands(&borrowed, "acme.keys"))]);
        let kept: Vec<_> = registry.commands().iter().filter_map(|c| c.item.hotkey.clone()).collect();
        for (i, a) in kept.iter().enumerate() {
            prop_assert!(kept.iter().skip(i + 1).all(|b| !a.overlaps(b)), "{a} overlaps a later key");
        }
        let first = registry.commands()[0].item.hotkey.as_ref().map(ToString::to_string);
        prop_assert_eq!(first.as_deref(), Some(keys[0]));
    }
}
