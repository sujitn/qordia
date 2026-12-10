//! Telemetry, sent to the OpenTelemetry collector that machine policy names (`TelemetryEndpoint`),
//! as much as `TelemetryMode` says: spans, posted as OTLP traces (ADR 0013).

use core::time::Duration;
use std::collections::BTreeMap;
use std::sync::Arc;

use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use opentelemetry_proto::tonic::resource::v1::Resource;
use opentelemetry_proto::tonic::trace::v1::{self as proto, ResourceSpans, ScopeSpans, Status};
use prost::Message as _;
use qordia_audit::{Span, SpanKind, Telemetry};
use qordia_auth::SecretStore;
use qordia_policy::TelemetryPolicy;

use crate::network::Network;
use crate::otlp::{PROTOBUF, attribute, nanos, scope};
use crate::post::{self, Posting};
use crate::queue::Queued;

static TRACES: Posting<Span> = Posting {
    kind: "OTLP",
    what: "spans",
    path: &["v1", "traces"],
    scheme: "Bearer",
    content_type: PROTOBUF,
    encode: otlp_traces,
};

/// Where spans go, if `policy` wants traces: its collector, reached over `network`, with the
/// token `secrets` keep in the `endpoint:<origin>` entry for it, if any. It sends from a thread of
/// its own, and connects, and reads its token, only once it has a span to send.
#[must_use]
pub fn telemetry_exporter(
    policy: &TelemetryPolicy,
    network: &Network,
    secrets: Option<&Arc<dyn SecretStore>>,
) -> Option<Arc<dyn Telemetry>> {
    if !policy.traces() {
        return None;
    }
    let spans = post::spawn(network, &policy.endpoint, &TRACES, secrets.cloned())?;
    Some(Arc::new(spans))
}

impl Telemetry for Queued<Span> {
    fn span(&self, span: Span) {
        self.take(span);
    }

    fn end(&self) {
        self.end_run();
    }

    fn flush(&self, within: Duration) {
        self.wait(within);
    }
}

/// An OTLP request of `spans`, each under the service of its app.
fn otlp_traces(spans: &[Span]) -> Vec<u8> {
    let mut services: BTreeMap<&str, Vec<proto::Span>> = BTreeMap::new();
    for span in spans {
        services
            .entry(span.service.as_str())
            .or_default()
            .push(encode(span));
    }
    let resource_spans = services.into_iter().map(|(service, spans)| ResourceSpans {
        resource: Some(Resource {
            attributes: vec![attribute("service.name", service)],
            ..Resource::default()
        }),
        scope_spans: vec![ScopeSpans {
            scope: Some(scope("qordia")),
            spans,
            ..ScopeSpans::default()
        }],
        ..ResourceSpans::default()
    });
    let request = ExportTraceServiceRequest {
        resource_spans: resource_spans.collect(),
    };
    request.encode_to_vec()
}

fn encode(span: &Span) -> proto::Span {
    let kind = match span.kind {
        SpanKind::Server => proto::span::SpanKind::Server,
        SpanKind::Consumer => proto::span::SpanKind::Consumer,
    };
    let attributes = span.attributes.iter();
    let attributes = attributes.map(|it| attribute(it.key(), it.value()));
    let status = span.error.map(|code| Status {
        code: proto::status::StatusCode::Error.into(),
        message: code.to_string(),
    });
    proto::Span {
        trace_id: span.trace.bytes().to_vec(),
        span_id: span.id.bytes().to_vec(),
        parent_span_id: span
            .parent
            .map(|parent| parent.bytes().to_vec())
            .unwrap_or_default(),
        name: span.name.clone(),
        kind: kind.into(),
        start_time_unix_nano: nanos(span.start),
        end_time_unix_nano: nanos(span.end),
        attributes: attributes.collect(),
        status,
        ..proto::Span::default()
    }
}

#[cfg(test)]
mod tests {
    use qordia_audit::{Attribute, SpanId, TraceId};
    use qordia_core::{AppId, ErrorCode, InstanceId, Timestamp};

    use super::*;

    fn span(service: &str, parent: Option<SpanId>) -> Span {
        Span {
            trace: TraceId::of_fdc3("5b8efff7-9803-8103-d269-b633813fc60c"),
            id: SpanId::new(7),
            parent,
            name: "broadcastRequest".to_owned(),
            kind: SpanKind::Server,
            service: AppId::parse(service).unwrap(),
            start: Timestamp::from_millis(1_765_359_000_123),
            end: Timestamp::from_millis(1_765_359_000_125),
            attributes: vec![Attribute::instance(&InstanceId::parse("b1").unwrap())],
            error: Some(ErrorCode::PermissionDenied),
        }
    }

    #[test]
    fn spans_go_under_the_service_of_their_app() {
        let spans = [span("chart", Some(SpanId::new(1))), span("blotter", None)];
        let request = ExportTraceServiceRequest::decode(&*otlp_traces(&spans)).unwrap();
        let services: Vec<_> = request
            .resource_spans
            .iter()
            .map(|it| it.resource.as_ref().unwrap().attributes[0].clone())
            .collect();
        assert_eq!(
            services,
            [
                attribute("service.name", "blotter"),
                attribute("service.name", "chart")
            ]
        );
        let sent = &request.resource_spans[0].scope_spans[0].spans[0];
        assert_eq!(sent.trace_id, spans[1].trace.bytes());
        assert_eq!(
            sent.parent_span_id,
            Vec::<u8>::new(),
            "the first of its trace"
        );
        assert_eq!(sent.start_time_unix_nano, 1_765_359_000_123_000_000);
        assert_eq!(sent.attributes, [attribute("qordia.instance", "b1")]);
        let status = sent.status.as_ref().unwrap();
        assert_eq!(status.message, "permission_denied");
        let got = &request.resource_spans[1].scope_spans[0].spans[0];
        assert_eq!(got.parent_span_id, SpanId::new(1).bytes());
    }
}
