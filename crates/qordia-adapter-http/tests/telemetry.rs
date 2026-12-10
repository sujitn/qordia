//! What reaches the collector's `/v1/metrics` at each `TelemetryMode`: the heartbeat alone, then
//! the desk's readings beside it.
#![cfg(test)]

mod support;

use core::time::Duration;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceRequest;
use opentelemetry_proto::tonic::common::v1::{KeyValue, any_value};
use opentelemetry_proto::tonic::metrics::v1::{metric, number_data_point};
use prost::Message as _;
use qordia_adapter_http::{Network, Readings, metrics_exporter};
use qordia_audit::{Attribute, Heartbeat, Measure, Metric, Sample, Value};
use qordia_core::fakes::FakeClock;
use qordia_core::{AppId, Timestamp};
use qordia_policy::{TelemetryMode, TelemetryPolicy};

use crate::support::{Got, http_server};

/// A point as a collector reads it: the metric's name, its value, and its attributes.
type Point = (String, f64, Vec<(String, String)>);

/// Runs an exporter at `mode`, for a desk that reads itself with `sample`, a few milliseconds a
/// round, until the collector has `enough` points. Then, the points, all of them posted to
/// `/v1/metrics`.
async fn exported(mode: TelemetryMode, sample: Sample, enough: usize) -> Vec<Point> {
    let (endpoint, got) = http_server("/v1/{signal}", &[]).await;
    let network = Network::new(&[], &[]).unwrap();
    let readings = Readings {
        desk: "acme-trading".to_owned(),
        heartbeat: Heartbeat {
            version: "0.4.0".to_owned(),
            webview: Some("143.0.3650.75".to_owned()),
            os: Some("Windows 11 Pro 26300".to_owned()),
        },
        sample,
        clock: Arc::new(FakeClock::new(Timestamp::from_millis(1_765_359_000_123))),
        every: Duration::from_millis(5),
    };
    let policy = TelemetryPolicy { mode, endpoint };
    let exporting = metrics_exporter(&policy, &network, None, readings).unwrap();
    let started = Instant::now();
    while points(&got).len() < enough {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "too few points"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(exporting);
    let paths = got.paths.lock().unwrap().clone();
    assert!(paths.iter().all(|path| path == "/v1/metrics"), "{paths:?}");
    points(&got)
}

fn points(got: &Got) -> Vec<Point> {
    let bodies = got.bodies.lock().unwrap().clone();
    let requests = bodies
        .iter()
        .map(|body| ExportMetricsServiceRequest::decode(&body[..]));
    let metrics = requests.flat_map(|request| request.unwrap().resource_metrics);
    let metrics = metrics.flat_map(|resource| {
        let named = texts(&resource.resource.unwrap().attributes);
        assert_eq!(
            named,
            [("service.name".to_owned(), "qordia-runtime".to_owned())]
        );
        resource
            .scope_metrics
            .into_iter()
            .flat_map(|scope| scope.metrics)
    });
    let points = metrics.flat_map(|metric| {
        let Some(metric::Data::Gauge(gauge)) = metric.data else {
            panic!("{} is not a gauge", metric.name)
        };
        let name = metric.name;
        gauge.data_points.into_iter().map(move |point| {
            let value = match point.value.unwrap() {
                number_data_point::Value::AsInt(whole) => f64::from(i32::try_from(whole).unwrap()),
                number_data_point::Value::AsDouble(real) => real,
            };
            (name.clone(), value, texts(&point.attributes))
        })
    });
    points.collect()
}

fn texts(attributes: &[KeyValue]) -> Vec<(String, String)> {
    let text = |value: &KeyValue| match value.value.clone().unwrap().value {
        Some(any_value::Value::StringValue(text)) => text,
        other => panic!("{other:?}"),
    };
    attributes
        .iter()
        .map(|it| (it.key.clone(), text(it)))
        .collect()
}

/// Whether `attributes` are the pairs `of`.
fn are(attributes: &[(String, String)], of: &[(&str, &str)]) -> bool {
    let pairs = attributes.iter().map(|(k, v)| (k.as_str(), v.as_str()));
    pairs.eq(of.iter().copied())
}

#[tokio::test]
async fn a_heartbeat_alone_says_the_versions_and_reads_nothing_of_the_desk() {
    let read = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&read);
    let sample: Sample = Box::new(move |_| {
        counted.fetch_add(1, Ordering::Relaxed);
        Vec::new()
    });
    let points = exported(TelemetryMode::Heartbeat, sample, 1).await;
    assert_eq!(read.load(Ordering::Relaxed), 0, "the desk is not read");
    let said = [
        ("qordia.version", "0.4.0"),
        ("qordia.webview.version", "143.0.3650.75"),
        ("os.description", "Windows 11 Pro 26300"),
        ("qordia.desk", "acme-trading"),
    ];
    for (name, value, attributes) in &points {
        assert_eq!((name.as_str(), *value), ("qordia.heartbeat", 1.0));
        assert!(are(attributes, &said), "{attributes:?}");
    }
}

#[tokio::test]
async fn with_metrics_the_desk_is_read_beside_the_heartbeat() {
    let chart = AppId::parse("chart").unwrap();
    let sample: Sample = Box::new(move |at| {
        let of = Attribute::processes("webview");
        vec![
            Metric::count(Measure::Windows, 2, at, Attribute::app(&chart)),
            Metric::new(Measure::Processor, Value::Real(12.5), at, of),
        ]
    });
    let points = exported(TelemetryMode::Metrics, sample, 3).await;
    let find = |wanted: &str| points.iter().find(|(name, ..)| name == wanted).unwrap();
    assert_eq!(find("qordia.heartbeat").1, 1.0);
    let windows = find("qordia.windows");
    let of = [("qordia.app", "chart"), ("qordia.desk", "acme-trading")];
    assert_eq!(windows.1, 2.0);
    assert!(are(&windows.2, &of), "{windows:?}");
    assert_eq!(find("qordia.process.cpu").1, 12.5);
}
