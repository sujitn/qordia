//! OTLP over HTTP: the protobuf the runtime sends to an OpenTelemetry collector itself, with the
//! message types of `opentelemetry-proto` (ADR 0013).

use opentelemetry_proto::tonic::common::v1::{AnyValue, InstrumentationScope, KeyValue, any_value};
use opentelemetry_proto::tonic::resource::v1::Resource;
use qordia_core::Timestamp;

/// The content type of an OTLP request.
pub(crate) const PROTOBUF: &str = "application/x-protobuf";

/// `time` as OTLP has it: in nanoseconds since 1970.
pub(crate) const fn nanos(time: Timestamp) -> u64 {
    time.as_millis().saturating_mul(1_000_000)
}

/// `text` as an OTLP value.
pub(crate) fn text(text: impl Into<String>) -> AnyValue {
    AnyValue {
        value: Some(any_value::Value::StringValue(text.into())),
    }
}

/// The attribute `key`, the text `value`.
pub(crate) fn attribute(key: &str, value: impl Into<String>) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: Some(text(value)),
        ..KeyValue::default()
    }
}

/// What sends: `service`, at `version`, on the computer named `host`.
pub(crate) fn resource(service: &str, version: &str, host: &str) -> Resource {
    Resource {
        attributes: vec![
            attribute("service.name", service),
            attribute("service.version", version),
            attribute("host.name", host),
        ],
        ..Resource::default()
    }
}

/// The part of the runtime that made what is sent, such as `qordia.audit`.
pub(crate) fn scope(name: &str) -> InstrumentationScope {
    InstrumentationScope {
        name: name.to_owned(),
        ..InstrumentationScope::default()
    }
}
