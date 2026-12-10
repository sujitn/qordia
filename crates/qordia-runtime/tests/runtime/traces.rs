//! The spans of what apps ask of the desk, when it keeps traces.

use core::time::Duration;

use qordia_audit::{Attribute, Span, SpanKind, TraceId};
use qordia_core::Clock as _;
use qordia_permissions::Command;
use qordia_types::ErrorCode;
use qordia_windows::fakes::Request;
use serde_json::json;

use crate::support::{Desk, app, desk};

/// The spans kept since the desk opened, from the first whose name is `first`.
fn spans_from(desk: &Desk, first: &str) -> Vec<Span> {
    let spans = desk.traced.spans();
    let at = spans.iter().position(|span| span.name == first);
    spans[at.expect(first)..].to_vec()
}

#[test]
fn a_broadcast_and_its_delivery_to_another_app_are_one_trace() {
    let desk = desk();
    let (blotter, chart) = (desk.joined("blotter"), desk.joined("chart"));
    let listen = json!({ "channelId": "fdc3.channel.1", "contextType": null });
    desk.post(&chart, "addContextListenerRequest", &listen);
    let trace = "5b8efff7-9803-8103-d269-b633813fc60c";
    let context = json!({ "type": "fdc3.instrument", "id": { "ticker": "AAPL" } });
    let broadcast = json!({ "channelId": "fdc3.channel.1", "context": context,
        "metadata": { "traceId": trace } });
    desk.post(&blotter, "broadcastRequest", &broadcast);

    let spans = spans_from(&desk, "broadcastRequest");
    let [sent, got] = spans.as_slice() else {
        panic!("{spans:?}")
    };
    assert_eq!(
        (sent.trace, got.trace),
        (TraceId::of_fdc3(trace), sent.trace)
    );
    assert_eq!(
        (sent.service.as_str(), got.service.as_str()),
        ("blotter", "chart")
    );
    assert_eq!(
        (sent.kind, got.kind),
        (SpanKind::Server, SpanKind::Consumer)
    );
    assert_eq!((sent.parent, got.parent), (None, Some(sent.id)));
    assert_eq!(got.name, "broadcastEvent");
    assert_eq!(sent.attributes, [Attribute::instance(&blotter)]);
    let about = [
        Attribute::instance(&chart),
        Attribute::channel("fdc3.channel.1"),
        Attribute::context_type("fdc3.instrument"),
    ];
    assert_eq!(got.attributes, about);
}

#[test]
fn a_context_an_app_gets_in_a_later_turn_is_in_the_trace_of_what_sent_it() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    let context = json!({ "type": "fdc3.instrument", "id": { "ticker": "AAPL" } });
    let open = json!({ "app": { "appId": "chart" }, "context": context });
    desk.post(&blotter, "openRequest", &open);
    let requests = desk.host.requests();
    let Some(Request::Open(spec)) = requests.last() else {
        panic!("no window asked for: {requests:?}")
    };
    desk.join(&spec.instance);
    let listen = json!({ "channelId": null, "contextType": null });
    desk.post(&spec.instance, "addContextListenerRequest", &listen);

    let spans = spans_from(&desk, "openRequest");
    let (sent, got) = (&spans[0], spans.last().unwrap());
    assert_eq!(
        (got.name.as_str(), got.service.as_str()),
        ("broadcastEvent", "chart")
    );
    assert_eq!((got.trace, got.parent), (sent.trace, Some(sent.id)));
    let listened = spans
        .iter()
        .find(|span| span.name == "addContextListenerRequest");
    assert_ne!(listened.unwrap().trace, sent.trace);
}

#[test]
fn an_app_launch_lasts_until_its_page_first_joins_the_agent() {
    let desk = desk();
    let chart = desk.runtime.launch_app(&app("chart")).unwrap();
    let asked = desk.clock.now();
    desk.wait(Duration::from_millis(850));
    desk.join(&chart);
    // The page reloads, and joins again with no span.
    desk.runtime.fdc3_connect(&chart, || {}).unwrap();

    let spans = spans_from(&desk, "app.launch");
    let [launched] = spans.as_slice() else {
        panic!("{spans:?}")
    };
    assert_eq!(
        (launched.service.as_str(), launched.kind),
        ("chart", SpanKind::Internal)
    );
    let joined = asked.saturating_add(Duration::from_millis(850));
    assert_eq!((launched.start, launched.end), (asked, joined));
    assert_eq!(launched.attributes, [Attribute::instance(&chart)]);
}

#[test]
fn a_message_that_sends_no_context_is_a_trace_of_its_own() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    desk.post(&blotter, "getInfoRequest", &json!({}));
    desk.post(&blotter, "getInfoRequest", &json!({}));
    let spans = spans_from(&desk, "getInfoRequest");
    assert_eq!(spans.len(), 2);
    assert_ne!(spans[0].trace, spans[1].trace);
    assert_eq!(spans[0].attributes, [Attribute::instance(&blotter)]);
}

#[test]
fn a_platform_call_ends_its_span_as_it_is_answered() {
    let desk = desk();
    let (blotter, chart) = (desk.joined("blotter"), desk.joined("chart"));
    desk.call(&chart, Command::CurrentWindow, &json!({})).ok();
    let refused = desk.call(&blotter, Command::LaunchApp, &json!({ "appId": "chart" }));
    let (code, _) = refused.error();
    let spans = spans_from(&desk, "current_window");
    let [asked, launched] = spans.as_slice() else {
        panic!("{spans:?}")
    };
    assert_eq!((asked.service.as_str(), asked.error), ("chart", None));
    assert_eq!(
        (launched.service.as_str(), launched.error),
        ("blotter", Some(code))
    );
    assert_eq!(launched.name, "launch_app");
    assert_eq!(code, ErrorCode::PermissionDenied);
}
