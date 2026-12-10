//! What a batch of audit records looks like to each kind of place: lines of JSON, a Splunk HTTP
//! Event Collector's events, OTLP logs and syslog messages. Each keeps the sealed line whole, so a
//! SIEM can check the chain.

use core::fmt::Write as _;

use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs, SeverityNumber};
use prost::Message as _;
use qordia_audit::Sealed;
use qordia_core::Timestamp;
use qordia_types::audit_event_v1::{AuditOutcome, AuditRecord};

use crate::otlp::{attribute, resource, scope, text};

/// Facility 13 of syslog: log audit.
const LOG_AUDIT: u16 = 13;
/// The severity of syslog for a failure.
const WARNING: u16 = 4;
/// The severity of syslog for the rest.
const INFORMATIONAL: u16 = 6;

/// One line of JSON for each record.
pub(super) fn lines(batch: &[Sealed]) -> Vec<u8> {
    let mut body = String::new();
    for sealed in batch {
        body.push_str(&sealed.line);
        body.push('\n');
    }
    body.into_bytes()
}

/// An event of a Splunk HTTP Event Collector for each record, at its time, from its computer.
pub(super) fn splunk(batch: &[Sealed]) -> Vec<u8> {
    let mut body = String::new();
    for Sealed { line, record } in batch {
        body.push('{');
        if let Some(time) = Timestamp::from_iso8601(&record.time) {
            let millis = time.as_millis();
            let _written = write!(body, "\"time\":{}.{:03},", millis / 1000, millis % 1000);
        }
        let host = serde_json::Value::from(record.machine.name.as_str());
        let source = record.service.name;
        let _written = writeln!(
            body,
            "\"host\":{host},\"source\":\"{source}\",\"sourcetype\":\"qordia:audit\",\"event\":{line}}}",
        );
    }
    body.into_bytes()
}

/// An OTLP request of a log for each record, as one service on one computer sends them.
pub(super) fn otlp_logs(batch: &[Sealed]) -> Vec<u8> {
    let Some(first) = batch.first() else {
        return Vec::new();
    };
    let (service, machine) = (&first.record.service, &first.record.machine);
    let name = service.name.to_string();
    let request = ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            resource: Some(resource(&name, &service.version, &machine.name)),
            scope_logs: vec![ScopeLogs {
                scope: Some(scope("qordia.audit")),
                log_records: batch.iter().map(log).collect(),
                ..ScopeLogs::default()
            }],
            ..ResourceLogs::default()
        }],
    };
    request.encode_to_vec()
}

/// The log of one record: its time, how severe, its type, and the sealed line as the body.
fn log(Sealed { line, record }: &Sealed) -> LogRecord {
    let at = Timestamp::from_iso8601(&record.time);
    let at = at.map_or(0, |at| at.as_millis().saturating_mul(1_000_000));
    let (number, severity) = if failed(record) {
        (SeverityNumber::Warn, "WARN")
    } else {
        (SeverityNumber::Info, "INFO")
    };
    LogRecord {
        time_unix_nano: at,
        observed_time_unix_nano: at,
        severity_number: number.into(),
        severity_text: severity.to_owned(),
        body: Some(text(line.as_str())),
        attributes: vec![attribute("event.name", record.type_.to_string())],
        event_name: record.type_.to_string(),
        ..LogRecord::default()
    }
}

/// A syslog message of RFC 5424 for the record, framed by its length as RFC 5425 and RFC 6587
/// say, from the process `pid`.
pub(super) fn syslog(Sealed { line, record }: &Sealed, pid: u32) -> String {
    let severity = if failed(record) {
        WARNING
    } else {
        INFORMATIONAL
    };
    let message = format!(
        "<{}>1 {} {} {} {pid} {} - {line}",
        LOG_AUDIT * 8 + severity,
        record.time,
        field(&record.machine.name, 255),
        field(&record.service.name.to_string(), 48),
        field(&record.type_.to_string(), 32),
    );
    format!("{} {message}", message.len())
}

fn failed(record: &AuditRecord) -> bool {
    record.outcome == AuditOutcome::Failure
}

/// `value` as a field of a syslog message's header: printable ASCII with no space, at most `most`
/// characters, or `-` for none.
fn field(value: &str, most: usize) -> String {
    let field: String = value
        .chars()
        .filter(char::is_ascii_graphic)
        .take(most)
        .collect();
    if field.is_empty() {
        "-".to_owned()
    } else {
        field
    }
}
