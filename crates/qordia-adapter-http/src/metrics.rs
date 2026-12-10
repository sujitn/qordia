//! The heartbeat and the desk's readings, sent to the collector that machine policy names
//! (`TelemetryEndpoint`), as much as `TelemetryMode` says, as OTLP metrics (ADR 0013): a round at
//! the start and then every [`ROUND`](qordia_audit::ROUND), one request each.

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;

use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceRequest;
use opentelemetry_proto::tonic::metrics::v1::{
    self as proto, Gauge, NumberDataPoint, ResourceMetrics, ScopeMetrics, number_data_point,
};
use prost::Message as _;
use qordia_audit::{Heartbeat, Measure, Metric, Rounds, Sample, Value};
use qordia_auth::SecretStore;
use qordia_core::Clock;
use qordia_policy::TelemetryPolicy;
use qordia_types::audit_event_v1::AuditServiceName;

use crate::network::Network;
use crate::otlp::{PROTOBUF, attributes, nanos, scope, service};
use crate::post::{self, Posting};
use crate::queue::Queued;

/// The metrics of one round, sent together.
type Round = Vec<Metric>;

static METRICS: Posting<Round> = Posting {
    kind: "OTLP",
    what: "metrics",
    path: &["v1", "metrics"],
    scheme: "Bearer",
    content_type: PROTOBUF,
    encode: otlp_metrics,
};

/// What a desk sends, and how often.
pub struct Readings {
    /// The desk's id, which every metric names.
    pub desk: String,
    /// What its heartbeat says.
    pub heartbeat: Heartbeat,
    /// What it reads of itself, if policy wants metrics. It runs on the exporter's thread.
    pub sample: Sample,
    /// When each round is.
    pub clock: Arc<dyn Clock>,
    /// The time between rounds: [`ROUND`](qordia_audit::ROUND), but in tests.
    pub every: Duration,
}

/// The exporter's thread, which sends a round every so often until this is dropped. The desk's
/// run ends without it, and a round not yet sent is lost then.
pub struct Exporting {
    _stop: SyncSender<()>,
}

/// Sends the heartbeat, and the desk's readings if `policy` wants metrics, to its collector,
/// reached over `network`, with the token `secrets` keep for it. `None` if no thread can send.
#[must_use]
pub fn metrics_exporter(
    policy: &TelemetryPolicy,
    network: &Network,
    secrets: Option<&Arc<dyn SecretStore>>,
    readings: Readings,
) -> Option<Exporting> {
    let queue = post::spawn(network, &policy.endpoint, &METRICS, secrets.cloned())?;
    let Readings {
        desk,
        heartbeat,
        sample,
        clock,
        every,
    } = readings;
    let rounds = Rounds::new(&desk, heartbeat, policy.metrics().then_some(sample));
    let (stop, stopped) = sync_channel(0);
    let thread = thread::Builder::new().name("qordia metrics".to_owned());
    let spawned = thread.spawn(move || send_rounds(&stopped, &queue, rounds, &*clock, every));
    spawned
        .inspect_err(|error| tracing::error!(%error, "cannot send metrics"))
        .ok()?;
    Some(Exporting { _stop: stop })
}

/// Queues the next of `rounds` `every` so often, until `stopped` ends.
fn send_rounds(
    stopped: &Receiver<()>,
    queue: &Queued<Round>,
    mut rounds: Rounds,
    clock: &dyn Clock,
    every: Duration,
) {
    loop {
        queue.take(rounds.next(clock.now()));
        if stopped.recv_timeout(every) != Err(RecvTimeoutError::Timeout) {
            break;
        }
    }
    queue.end_run();
}

/// An OTLP request of the metrics of `rounds`, as gauges of the runtime.
fn otlp_metrics(rounds: &[Round]) -> Vec<u8> {
    let mut measured: BTreeMap<Measure, Vec<NumberDataPoint>> = BTreeMap::new();
    for metric in rounds.iter().flatten() {
        measured
            .entry(metric.measure)
            .or_default()
            .push(point(metric));
    }
    let metrics = measured
        .into_iter()
        .map(|(measure, data_points)| proto::Metric {
            name: measure.name().to_owned(),
            unit: measure.unit().to_owned(),
            data: Some(proto::metric::Data::Gauge(Gauge { data_points })),
            ..proto::Metric::default()
        });
    let request = ExportMetricsServiceRequest {
        resource_metrics: vec![ResourceMetrics {
            resource: Some(service(&AuditServiceName::QordiaRuntime.to_string())),
            scope_metrics: vec![ScopeMetrics {
                scope: Some(scope("qordia")),
                metrics: metrics.collect(),
                ..ScopeMetrics::default()
            }],
            ..ResourceMetrics::default()
        }],
    };
    request.encode_to_vec()
}

fn point(metric: &Metric) -> NumberDataPoint {
    let value = match metric.value {
        Value::Whole(whole) => {
            number_data_point::Value::AsInt(i64::try_from(whole).unwrap_or(i64::MAX))
        }
        Value::Real(real) => number_data_point::Value::AsDouble(real),
    };
    NumberDataPoint {
        attributes: attributes(&metric.attributes),
        time_unix_nano: nanos(metric.at),
        value: Some(value),
        ..NumberDataPoint::default()
    }
}
