//! A desk on fake ports: a recording window host, sequential ids, a recording event sink, a
//! recording transport, a fake clock and a canned fetcher.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use qordia_core::fakes::{FakeClock, SequentialIdGen};
use qordia_core::{AppId, InstanceId, Timestamp};
use qordia_fdc3::fakes::RecordingTransport;
use qordia_runtime::{
    Event, EventSink, Fetch, FetchError, Fetched, ManifestSource, Ports, Runtime, load_manifest,
};
use qordia_windows::HostEvent;
use qordia_windows::fakes::FakeWindowHost;
use url::Url;

pub(crate) fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub(crate) fn fixture(name: &str) -> ManifestSource {
    ManifestSource::File(fixture_path(name))
}

/// Runs a future that completes without waiting, as every fake here does.
pub(crate) fn now<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the fake future was pending"),
    }
}

/// Answers every fetch with one body, as if served from `url`.
pub(crate) struct CannedFetch(pub(crate) Result<Fetched, FetchError>);

impl Fetch for CannedFetch {
    fn fetch(
        &self,
        _url: &Url,
        _max: usize,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send {
        std::future::ready(self.0.clone())
    }
}

pub(crate) fn no_fetch() -> CannedFetch {
    CannedFetch(Err(FetchError::Failed("not used".to_owned())))
}

#[derive(Default)]
pub(crate) struct Recorder(pub(crate) Mutex<Vec<Event>>);

impl EventSink for Recorder {
    fn publish(&self, event: &Event) {
        self.0.lock().unwrap().push(event.clone());
    }
}

pub(crate) struct Desk {
    pub(crate) runtime: Runtime,
    pub(crate) host: Arc<FakeWindowHost>,
    pub(crate) events: Arc<Recorder>,
    pub(crate) sent: Arc<RecordingTransport>,
    pub(crate) clock: Arc<FakeClock>,
}

impl Desk {
    /// Reports the window of `instance` open, as the host would.
    pub(crate) fn opened(&self, instance: &InstanceId) {
        let opened = HostEvent::Opened(instance.clone());
        self.runtime.on_host_event(&opened).unwrap();
    }
}

pub(crate) fn desk() -> Desk {
    let manifest = now(load_manifest(&fixture("qordia.json"), &no_fetch())).unwrap();
    let (host, events) = (
        Arc::new(FakeWindowHost::new()),
        Arc::new(Recorder::default()),
    );
    let sent = Arc::new(RecordingTransport::new());
    let clock = Arc::new(FakeClock::new(Timestamp::from_millis(1_796_211_045_123)));
    let ports = Ports {
        host: host.clone(),
        ids: Arc::new(SequentialIdGen::new()),
        events: events.clone(),
        transport: sent.clone(),
        clock: clock.clone(),
    };
    Desk {
        runtime: Runtime::new(manifest, ports),
        host,
        events,
        sent,
        clock,
    }
}

pub(crate) fn app(id: &str) -> AppId {
    AppId::parse(id).unwrap()
}
