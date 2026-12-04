//! The desktop agent through the runtime: identity from the window registry, windows opened
//! under the agent's ids, every way such a window fails, and time passing.

use core::cell::Cell;
use core::time::Duration;

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{InstanceId, Limit};
use qordia_fdc3::Rejection;
use qordia_permissions::Command;
use qordia_runtime::RuntimeError;
use qordia_types::ErrorCode;
use qordia_windows::fakes::Request;
use qordia_windows::{HostError, HostEvent, WindowError};
use serde_json::{Value, json};

use crate::support::{Desk, app, desk};

const NOTHING: Vec<(String, Value)> = Vec::new();

/// Asks the agent, from `from`, to open the chart.
fn request_chart(desk: &Desk, from: &InstanceId) {
    let chart = json!({ "app": { "appId": "chart" } });
    desk.post(from, "openRequest", &chart);
}

/// Opens the chart from `from`, and returns the instance whose window the agent asked for.
fn open_chart(desk: &Desk, from: &InstanceId) -> InstanceId {
    request_chart(desk, from);
    let requests = desk.host.requests();
    let Some(Request::Open(spec)) = requests.last() else {
        panic!("no window asked for: {requests:?}")
    };
    assert_eq!(spec.key.as_str(), "chart");
    spec.instance.clone()
}

/// The open `opener` asked for failed with `ErrorOnLaunch`.
fn assert_error_on_launch(desk: &Desk, opener: &InstanceId) {
    let (to, answer) = desk.one_sent();
    assert_eq!(to, opener.to_string());
    assert_eq!(answer["payload"], json!({ "error": "ErrorOnLaunch" }));
}

#[test]
fn a_page_joins_as_the_app_its_window_is() {
    let desk = desk();
    let instance = desk.runtime.launch_app(&app("blotter")).unwrap();
    // Before the host reports its window open.
    let attached = Cell::new(false);
    desk.runtime
        .fdc3_connect(&instance, || attached.set(true))
        .unwrap();
    assert!(attached.get(), "the host routes the page's messages");
    desk.post(&instance, "getInfoRequest", &json!({}));
    let (to, info) = desk.one_sent();
    assert_eq!(to, instance.to_string());
    let caller = &info["payload"]["implementationMetadata"]["appMetadata"];
    assert_eq!(caller["appId"], "blotter");
    assert_eq!(caller["instanceId"], instance.to_string());

    let stranger = InstanceId::generate(&SequentialIdGen::starting_at(99));
    let unknown = WindowError::UnknownInstance(stranger.clone());
    let refused = desk
        .runtime
        .fdc3_connect(&stranger, || panic!("attached an unknown window"));
    assert_eq!(refused, Err(RuntimeError::Window(unknown)));
    let unheard = desk.runtime.fdc3_post(&stranger, "{}");
    let not_connected = Rejection::NotConnected(stranger);
    assert_eq!(unheard, Err(RuntimeError::Agent(not_connected)));
}

#[test]
fn an_open_launches_under_the_agents_id_and_is_answered_once_the_app_joins() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    let chart = open_chart(&desk, &blotter);
    assert_eq!(desk.sent.take(), NOTHING, "the open waits for the chart");
    desk.join(&chart);
    let (to, answer) = desk.one_sent();
    assert_eq!(to, blotter.to_string());
    assert_eq!(answer["type"], "openResponse");
    let opened = &answer["payload"]["appIdentifier"];
    assert_eq!(
        *opened,
        json!({ "appId": "chart", "instanceId": chart.to_string() })
    );
    let (launched, _) = desk.events.take().pop().unwrap();
    assert_eq!(launched["type"], "app.launched");
    assert_eq!(launched["window"]["instanceId"], chart.to_string());
}

#[test]
fn an_open_the_host_refuses_fails_with_error_on_launch() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    desk.host.refuse_with(HostError::Failed("no".to_owned()));
    request_chart(&desk, &blotter);
    assert_error_on_launch(&desk, &blotter);
}

#[test]
fn an_open_past_the_apps_window_cap_fails_with_error_on_launch() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    for _ in 0..Limit::WindowsPerApp.max() {
        desk.runtime.launch_app(&app("chart")).unwrap();
    }
    request_chart(&desk, &blotter);
    assert_error_on_launch(&desk, &blotter);
}

#[test]
fn an_open_whose_window_fails_fails_with_error_on_launch() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    let instance = open_chart(&desk, &blotter);
    let reason = HostError::Failed("no".to_owned());
    let failed = HostEvent::OpenFailed { instance, reason };
    desk.runtime.on_host_event(&failed).unwrap();
    assert_error_on_launch(&desk, &blotter);
}

#[test]
fn an_open_whose_window_closes_before_the_app_joins_fails_with_error_on_launch() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    let chart = open_chart(&desk, &blotter);
    desk.opened(&chart);
    desk.runtime
        .on_host_event(&HostEvent::Closed(chart))
        .unwrap();
    assert_error_on_launch(&desk, &blotter);
}

#[test]
fn time_passing_times_an_open_out() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    let chart = open_chart(&desk, &blotter);
    desk.opened(&chart);
    desk.clock.advance(Duration::from_millis(29_999));
    desk.runtime.tick();
    assert_eq!(desk.sent.take(), NOTHING);
    desk.clock.advance(Duration::from_millis(1));
    desk.runtime.tick();
    let (to, answer) = desk.one_sent();
    assert_eq!(to, blotter.to_string());
    assert_eq!(answer["payload"], json!({ "error": "ApiTimeout" }));
}

#[test]
fn an_app_closes_through_the_agent_or_hears_that_it_cannot() {
    let desk = desk();
    let blotter = desk.joined("blotter");
    desk.post(&blotter, "closeRequest", &json!({}));
    let asked = Some(Request::Close(blotter.clone()));
    assert_eq!(desk.host.requests().pop(), asked);
    assert_eq!(desk.sent.take(), NOTHING);

    desk.host.refuse_with(HostError::Failed("no".to_owned()));
    desk.post(&blotter, "closeRequest", &json!({}));
    let (to, answer) = desk.one_sent();
    assert_eq!(to, blotter.to_string());
    assert_eq!(answer["payload"], json!({ "error": "ErrorOnClose" }));
}

#[test]
fn a_page_closes_its_own_window_even_before_the_host_reports_it_open() {
    let desk = desk();
    let chart = desk.runtime.launch_app(&app("chart")).unwrap();
    desk.runtime.fdc3_connect(&chart, || {}).unwrap();
    let close = || desk.call(&chart, Command::CloseWindow, &json!({}));
    assert_eq!(close().ok(), Value::Null);
    let requests = desk.host.requests();
    assert_eq!(requests.last(), Some(&Request::Close(chart.clone())));

    let closed = HostEvent::Closed(chart.clone());
    desk.runtime.on_host_event(&closed).unwrap();
    // The host's report of the window opening comes too late to count.
    desk.opened(&chart);
    assert_eq!(desk.events.take(), []);
    assert_eq!(close().error().0, ErrorCode::NotFound);
    let unheard = desk.runtime.fdc3_post(&chart, "{}");
    let left = Rejection::NotConnected(chart);
    assert_eq!(unheard, Err(RuntimeError::Agent(left)));
}
