//! Interceptors: while one listens, each app's broadcast waits for the listening interceptors in
//! turn, and goes on unless one blocks it. One that does not answer in time lets it through. The
//! rules of who is asked and when are `qordia-modules`'; these tests run them on a desk.

use core::time::Duration;

use qordia_core::InstanceId;
use qordia_modules::STRIKES;
use qordia_permissions::Command;
use qordia_types::ErrorCode;
use qordia_windows::HostEvent;
use serde_json::{Value, json};

use crate::choosing::{desk_of, start, started, window};
use crate::inspecting::{activity, inspect, once};
use crate::layouts::{CHANNEL, broadcast, current, instrument};
use crate::support::{Answered, Desk};

/// A module granted `broadcasts.intercept`, whose interceptor `<id>.broadcasts` comes at `order`.
fn interceptor(id: &str, order: u32) -> Value {
    json!({"id": id, "version": "1.0.0", "engine": "*", "title": id, "main": "index.js",
        "permissions": ["broadcasts.intercept", "desk.inspect"],
        "contributes": {"interceptors": [
            {"id": format!("{id}.broadcasts"), "on": "fdc3.broadcast", "order": order}]}})
}

fn listen(desk: &Desk, page: &InstanceId, interceptor: &str, listening: bool) -> Answered {
    let args = json!({ "interceptor": interceptor, "listening": listening });
    desk.call_module(page, Command::ListenInterceptor, &args)
}

/// A desk started with `--dev` whose audit module, then its guard, listen for broadcasts, and
/// whose blotter is on a user channel: the audit's page, the guard's and the blotter's.
fn guarded() -> (Desk, [InstanceId; 3]) {
    let mut desk = desk_of(&[
        interceptor("acme.guard", 200),
        interceptor("acme.audit", 100),
    ]);
    desk.runtime = desk.runtime.with_dev(true);
    let (desk, opened) = start(desk);
    let pages = [window(&opened, "acme.audit"), window(&opened, "acme.guard")];
    for (page, id) in pages.iter().zip(["acme.audit", "acme.guard"]) {
        let listened = listen(&desk, page, &format!("{id}.broadcasts"), true);
        assert!(listened.ok().is_null());
    }
    let blotter = window(&opened, "blotter");
    desk.runtime.fdc3_connect(&blotter, || {}).unwrap();
    desk.post(
        &blotter,
        "joinUserChannelRequest",
        &json!({ "channelId": CHANNEL }),
    );
    desk.sent.take();
    let [audit, guard] = pages;
    (desk, [audit, guard, blotter])
}

/// The questions since the last look, and the page asked each.
fn questions(desk: &Desk) -> Vec<(Value, InstanceId)> {
    let events = desk.events.take().into_iter();
    let asked = events.filter(|(event, _)| event["type"] == "interception.requested");
    let asked = asked.map(|(event, to)| {
        let [page] = &to[..] else { panic!("{to:?}") };
        (event, page.clone())
    });
    asked.collect()
}

/// The one question since the last look: its number, the question, and the page asked.
fn one_question(desk: &Desk) -> (u64, Value, InstanceId) {
    let asked = questions(desk);
    let [(question, page)] = &asked[..] else {
        panic!("{asked:?}")
    };
    (
        question["id"].as_u64().unwrap(),
        question.clone(),
        page.clone(),
    )
}

fn answer(desk: &Desk, page: &InstanceId, id: u64, block: Option<&str>) {
    let args = json!({ "id": id, "block": block });
    let answered = desk.call_module(page, Command::AnswerInterceptor, &args);
    assert!(answered.ok().is_null());
}

/// What the blotter's broadcasts were answered with since the last look.
fn answered(desk: &Desk) -> Vec<Value> {
    let sent = desk.sent.take().into_iter();
    let responses = sent.filter(|(_, message)| message["type"] == "broadcastResponse");
    responses
        .map(|(_, mut message)| message["payload"].take())
        .collect()
}

const NONE: [Value; 0] = [];

#[test]
fn a_broadcast_waits_for_each_interceptor_in_order_then_goes_on() {
    let (desk, [audit, guard, blotter]) = guarded();
    broadcast(&desk, &blotter, &instrument("IBM"));
    assert_eq!(answered(&desk), NONE);
    let (id, question, page) = one_question(&desk);
    assert_eq!(page, audit);
    assert_eq!(question["interceptor"], "acme.audit.broadcasts");
    assert_eq!(question["channelId"], CHANNEL);
    assert_eq!(question["context"], instrument("IBM"));
    let source = json!({ "appId": "blotter", "instanceId": blotter.as_str() });
    assert_eq!(question["metadata"]["source"], source);
    answer(&desk, &audit, id, None);
    assert_eq!(answered(&desk), NONE);

    let (id, _, page) = one_question(&desk);
    assert_eq!(page, guard);
    answer(&desk, &guard, id, None);
    assert_eq!(answered(&desk), [json!({})]);
    assert_eq!(current(&desk, &blotter)["context"], instrument("IBM"));
}

#[test]
fn a_blocked_broadcast_reaches_nobody_and_its_app_hears_access_denied() {
    let (desk, [audit, guard, blotter]) = guarded();
    broadcast(&desk, &blotter, &instrument("IBM"));
    answer(&desk, &audit, one_question(&desk).0, None);
    answer(
        &desk,
        &guard,
        one_question(&desk).0,
        Some("not during the close"),
    );
    assert_eq!(answered(&desk), [json!({ "error": "AccessDenied" })]);
    assert_eq!(current(&desk, &blotter)["context"], Value::Null);
    let activity = activity(&inspect(&desk, &guard).ok());
    let blocked = once("interceptor.blocked", "acme.guard: not during the close");
    assert!(activity.contains(&blocked), "{activity:?}");
}

#[test]
fn only_the_page_asked_answers_and_only_in_time() {
    let (desk, [audit, guard, blotter]) = guarded();
    broadcast(&desk, &blotter, &instrument("IBM"));
    let (id, ..) = one_question(&desk);
    answer(&desk, &guard, id, Some("not mine to answer"));
    assert_eq!(answered(&desk), NONE);
    desk.wait(Duration::from_secs(1));
    let (next, _, page) = one_question(&desk);
    assert_eq!(page, guard);
    answer(&desk, &audit, id, Some("too late"));
    assert_eq!(answered(&desk), NONE);
    answer(&desk, &guard, next, None);
    assert_eq!(answered(&desk), [json!({})]);
}

#[test]
fn a_slow_interceptor_lets_broadcasts_through_and_is_not_asked_after_three_in_a_row() {
    let (desk, [audit, guard, blotter]) = guarded();
    listen(&desk, &guard, "acme.guard.broadcasts", false).ok();
    for _ in 0..STRIKES {
        broadcast(&desk, &blotter, &instrument("IBM"));
        assert_eq!(one_question(&desk).2, audit);
        desk.wait(Duration::from_millis(999));
        assert_eq!(answered(&desk), NONE);
        desk.wait(Duration::from_millis(1));
        assert_eq!(answered(&desk), [json!({})]);
    }
    broadcast(&desk, &blotter, &instrument("IBM"));
    assert_eq!(questions(&desk), []);
    assert_eq!(answered(&desk), [json!({})]);
    let activity = activity(&inspect(&desk, &guard).ok());
    let out = "acme.audit.broadcasts: no longer asked, till its page listens for it again";
    assert!(
        activity.contains(&once("interceptor.timedOut", out)),
        "{activity:?}"
    );

    // Once its page listens again, as a page does when it loads again, it is asked again.
    listen(&desk, &audit, "acme.audit.broadcasts", true).ok();
    broadcast(&desk, &blotter, &instrument("IBM"));
    assert_eq!(one_question(&desk).2, audit);
}

#[test]
fn a_question_passes_at_once_when_its_page_stops_listening_or_goes() {
    let (desk, [audit, guard, blotter]) = guarded();
    broadcast(&desk, &blotter, &instrument("IBM"));
    questions(&desk);
    listen(&desk, &audit, "acme.audit.broadcasts", false).ok();
    assert_eq!(one_question(&desk).2, guard);
    desk.runtime.page_left(&guard);
    assert_eq!(answered(&desk), [json!({})]);

    // With no interceptor listening, broadcasts are not held.
    broadcast(&desk, &blotter, &instrument("IBM"));
    assert_eq!(questions(&desk), []);
    assert_eq!(answered(&desk), [json!({})]);
}

#[test]
fn a_broadcast_held_when_its_app_closes_or_loads_again_reaches_nobody() {
    for closes in [true, false] {
        let (desk, [audit, _, blotter]) = guarded();
        broadcast(&desk, &blotter, &instrument("IBM"));
        let (id, ..) = one_question(&desk);
        if closes {
            let closed = HostEvent::Closed(blotter.clone());
            desk.runtime.on_host_event(&closed).unwrap();
        } else {
            desk.runtime.page_left(&blotter);
        }
        answer(&desk, &audit, id, None);
        desk.wait(Duration::from_secs(5));
        assert_eq!(questions(&desk), []);
        let chart = desk.joined("chart");
        let context = &current(&desk, &chart)["context"];
        assert_eq!(context, &Value::Null, "closes: {closes}");
    }
}

#[test]
fn a_module_listens_only_for_its_own_interceptors_and_only_once_granted() {
    let mut plain = interceptor("acme.plain", 100);
    plain["permissions"] = json!([]);
    let (desk, opened) = started(&[interceptor("acme.audit", 100), plain]);
    let audit = window(&opened, "acme.audit");
    let (code, message) = listen(&desk, &audit, "acme.plain.broadcasts", true).error();
    assert_eq!(code, ErrorCode::NotFound);
    let none = "module `acme.audit` runs no interceptor `acme.plain.broadcasts` on this desk: \
        list it under `contributes.interceptors` in its qordia-module.json; past the desk's first \
        8, an interceptor is left out";
    assert_eq!(message, none);

    let plain = window(&opened, "acme.plain");
    let (code, message) = listen(&desk, &plain, "acme.plain.broadcasts", true).error();
    assert_eq!(code, ErrorCode::PermissionDenied);
    let needs = "module `acme.plain` needs the `broadcasts.intercept` permission in its \
        qordia-module.json";
    assert!(message.contains(needs), "{message}");

    let blotter = window(&opened, "blotter");
    let args = json!({ "interceptor": "acme.audit.broadcasts", "listening": true });
    let (code, _) = desk
        .call(&blotter, Command::ListenInterceptor, &args)
        .error();
    assert_eq!(code, ErrorCode::PermissionDenied);
}
