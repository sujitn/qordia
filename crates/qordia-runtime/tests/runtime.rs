//! The use cases against fake ports: a recording window host, sequential ids, a recording
//! event sink and a canned fetcher.
#![cfg(test)]

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use qordia_core::fakes::SequentialIdGen;
use qordia_core::{AppId, Limit};
use qordia_permissions::{Command, Origin};
use qordia_runtime::{
    Event, EventSink, Fetch, FetchError, Fetched, LoadError, ManifestSource, Ports, Runtime,
    RuntimeError, load_bytes, load_manifest,
};
use qordia_windows::fakes::{FakeWindowHost, Request};
use qordia_windows::{Content, HostError, HostEvent, Size, WindowError};
use url::Url;

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn fixture(name: &str) -> ManifestSource {
    ManifestSource::File(fixture_path(name))
}

/// Runs a future that completes without waiting, as every fake here does.
fn now<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the fake future was pending"),
    }
}

/// Answers every fetch with one body, as if served from `url`.
struct CannedFetch(Result<Fetched, FetchError>);

impl Fetch for CannedFetch {
    fn fetch(
        &self,
        _url: &Url,
        _max: usize,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send {
        std::future::ready(self.0.clone())
    }
}

fn no_fetch() -> CannedFetch {
    CannedFetch(Err(FetchError::Failed("not used".to_owned())))
}

#[derive(Default)]
struct Recorder(Mutex<Vec<Event>>);

impl EventSink for Recorder {
    fn publish(&self, event: &Event) {
        self.0.lock().unwrap().push(event.clone());
    }
}

struct Desk {
    runtime: Runtime,
    host: Arc<FakeWindowHost>,
    events: Arc<Recorder>,
}

fn desk() -> Desk {
    let manifest = now(load_manifest(&fixture("qordia.json"), &no_fetch())).unwrap();
    let (host, events) = (
        Arc::new(FakeWindowHost::new()),
        Arc::new(Recorder::default()),
    );
    let ports = Ports {
        host: host.clone(),
        ids: Arc::new(SequentialIdGen::new()),
        events: events.clone(),
    };
    Desk {
        runtime: Runtime::new(manifest, ports),
        host,
        events,
    }
}

fn app(id: &str) -> AppId {
    AppId::parse(id).unwrap()
}

#[test]
fn a_launched_app_opens_then_closes_with_events() {
    let desk = desk();
    let instance = desk.runtime.launch_app(&app("blotter")).unwrap();
    let requests = desk.host.requests();
    let [Request::Open(spec)] = requests.as_slice() else {
        panic!("expected one open request, got {requests:?}")
    };
    assert_eq!(
        (spec.key.as_str(), spec.title.as_str()),
        ("blotter", "Blotter")
    );
    assert_eq!(
        spec.content,
        Content::Bundle {
            path: "/index.html".to_owned()
        }
    );
    assert_eq!(spec.size, Size::new(900, 600).unwrap());
    assert!(
        desk.events.0.lock().unwrap().is_empty(),
        "launched only once the host reports it"
    );

    desk.runtime
        .on_host_event(&HostEvent::Opened(instance.clone()))
        .unwrap();
    desk.runtime.close_app(&instance).unwrap();
    assert_eq!(
        desk.host.requests().last(),
        Some(&Request::Close(instance.clone()))
    );
    desk.runtime
        .on_host_event(&HostEvent::Closed(instance.clone()))
        .unwrap();

    let events = desk.events.0.lock().unwrap().clone();
    let launched = Event::AppLaunched {
        app: app("blotter"),
        instance: instance.clone(),
    };
    assert_eq!(
        events,
        [
            launched,
            Event::AppClosed {
                app: app("blotter"),
                instance: instance.clone()
            }
        ]
    );
    assert_eq!(events[0].name(), "app.launched");
    assert_eq!(events[1].name(), "app.closed");
    assert_eq!(
        desk.runtime.close_app(&instance),
        Err(RuntimeError::Window(WindowError::UnknownInstance(instance)))
    );
}

#[test]
fn a_window_still_opening_cannot_be_closed_yet() {
    let desk = desk();
    let instance = desk.runtime.launch_app(&app("chart")).unwrap();
    let early = desk.runtime.close_app(&instance);
    let still = WindowError::StillOpening(instance.clone());
    assert_eq!(early, Err(RuntimeError::Window(still)));
    desk.runtime
        .on_host_event(&HostEvent::Opened(instance.clone()))
        .unwrap();
    assert_eq!(desk.runtime.close_app(&instance), Ok(()));
}

#[test]
fn unknown_apps_and_contradictory_reports_are_errors() {
    let desk = desk();
    assert_eq!(
        desk.runtime.launch_app(&app("nope")),
        Err(RuntimeError::UnknownApp(app("nope")))
    );
    let instance = desk.runtime.launch_app(&app("chart")).unwrap();
    desk.runtime
        .on_host_event(&HostEvent::Opened(instance.clone()))
        .unwrap();
    let again = desk
        .runtime
        .on_host_event(&HostEvent::Opened(instance.clone()));
    assert_eq!(
        again,
        Err(RuntimeError::Window(WindowError::IllegalTransition(
            instance
        )))
    );
}

#[test]
fn a_refused_request_frees_its_slot() {
    let desk = desk();
    let refusal = HostError::Failed("no display".to_owned());
    desk.host.refuse_with(refusal.clone());
    for _ in 0..=Limit::WindowsPerApp.max() {
        assert_eq!(
            desk.runtime.launch_app(&app("blotter")),
            Err(RuntimeError::Host(refusal.clone()))
        );
    }
    let failed = HostEvent::OpenFailed {
        instance: qordia_core::InstanceId::parse("x").unwrap(),
        reason: refusal,
    };
    assert_eq!(desk.runtime.on_host_event(&failed), Ok(()));
    assert!(desk.events.0.lock().unwrap().is_empty());
}

#[test]
fn the_start_workspace_opens_in_order() {
    let desk = desk();
    assert_eq!(desk.runtime.launch_start_workspace(), []);
    let keys: Vec<String> = desk
        .host
        .requests()
        .iter()
        .map(|r| match r {
            Request::Open(spec) => spec.key.to_string(),
            Request::Close(_) => String::new(),
        })
        .collect();
    assert_eq!(keys, ["blotter", "chart"]);
}

#[test]
fn access_follows_each_apps_permissions() {
    let desk = desk();
    let access = desk.runtime.access();
    assert_eq!(access.len(), 2);
    assert_eq!(
        (access[0].origin.clone(), access[0].commands.len()),
        (Origin::Local, 0)
    );
    let origin = Url::parse("https://charts.example").unwrap().origin();
    assert_eq!(access[1].origin, Origin::Remote(origin));
    assert!(access[1].commands.contains(&Command::LaunchApp));
    assert_eq!(desk.runtime.manifest().platform().name, "Test Desk");
}

#[test]
fn a_bad_manifest_names_its_location_field_and_fix() {
    let error = now(load_manifest(&fixture("bad/qordia.json"), &no_fetch())).unwrap_err();
    let text = error.to_string();
    assert!(text.starts_with("invalid manifest file:///"), "{text}");
    assert!(text.contains("bad/qordia.json\nthe manifest has 1 problem\nat apps[0].type: unknown variant `native`, expected `web`"), "{text}");
    assert!(
        text.ends_with("fix: use one of the expected values"),
        "{text}"
    );
    let missing = now(load_manifest(&fixture("missing.json"), &no_fetch())).unwrap_err();
    assert!(matches!(missing, LoadError::Read { .. }));
}

#[test]
fn a_fetched_manifest_resolves_against_its_final_url() {
    let body = std::fs::read(fixture_path("qordia.json")).unwrap();
    let final_url = Url::parse("https://desks.example/trading/qordia.json").unwrap();
    let fetch = CannedFetch(Ok(Fetched {
        url: final_url,
        body,
    }));
    let source = ManifestSource::Url {
        url: Url::parse("https://short.example/d").unwrap(),
        from_link: true,
    };
    let manifest = now(load_manifest(&source, &fetch)).unwrap();
    assert_eq!(manifest.desk_id(), "test-desk.https.desks.example-3a443");

    let refused = CannedFetch(Err(FetchError::Status(404)));
    let error = now(load_manifest(&source, &refused)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "cannot fetch https://short.example/d: the server answered with status 404"
    );
    let binary = CannedFetch(Ok(Fetched {
        url: Url::parse("https://desks.example/q").unwrap(),
        body: vec![0xff],
    }));
    let error = now(load_manifest(&source, &binary)).unwrap_err();
    assert!(
        error.to_string().contains("the manifest is not UTF-8 text"),
        "{error}"
    );
}

#[test]
fn bytes_past_the_cap_are_refused() {
    let url = Url::from_file_path(fixture_path("qordia.json")).unwrap();
    let size = std::fs::metadata(fixture_path("qordia.json"))
        .unwrap()
        .len();
    let size = usize::try_from(size).unwrap();
    let at_cap = now(load_bytes(&url, size, &no_fetch())).unwrap();
    assert_eq!(at_cap.body.len(), size);
    let error = now(load_bytes(&url, size - 1, &no_fetch())).unwrap_err();
    assert!(
        matches!(error, LoadError::TooLarge { max, .. } if max == size - 1),
        "{error}"
    );
}
