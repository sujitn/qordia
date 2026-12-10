//! Every type of audit record reaches each kind of place: a syslog server, an OpenTelemetry
//! collector, a Splunk HTTP Event Collector and a server of JSON lines.
#![cfg(test)]

use core::time::Duration;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::http::HeaderMap;
use axum::routing::post;
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::common::v1::any_value::Value;
use prost::Message as _;
use qordia_adapter_http::{Network, audit_sinks};
use qordia_audit::fakes::{RecordedAudit, about, one_of_each, origin};
use qordia_audit::{AuditSink, Auditor};
use qordia_auth::SecretStore;
use qordia_auth::fakes::MemorySecrets;
use qordia_core::Timestamp;
use qordia_core::fakes::FakeClock;
use qordia_policy::AuditDestination;
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use syslog_rfc5424::SyslogFacility;
use tokio::io::AsyncReadExt as _;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use url::Url;

/// What a server was sent, each request or connection's bytes, and the `Authorization` of each.
#[derive(Clone, Default)]
struct Got {
    bodies: Arc<Mutex<Vec<Vec<u8>>>>,
    tokens: Arc<Mutex<Vec<String>>>,
}

/// A listener on a loopback port, its port, and where a server on it keeps what it is sent.
async fn loopback() -> (TcpListener, u16, Got) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port, Got::default())
}

/// A syslog server on a loopback port, over TLS with `tls`, and what it was sent. It reads until
/// the sink ends the connection.
async fn syslog_server(tls: Option<TlsAcceptor>) -> (u16, Got) {
    let (listener, port, got) = loopback().await;
    let kept = got.clone();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket: Box<dyn tokio::io::AsyncRead + Send + Unpin> = match tls {
            Some(tls) => Box::new(tls.accept(socket).await.unwrap()),
            None => Box::new(socket),
        };
        let mut chunk = vec![0; 64 * 1024];
        while let Ok(read @ 1..) = socket.read(&mut chunk).await {
            kept.bodies.lock().unwrap().push(chunk[..read].to_vec());
        }
    });
    (port, got)
}

/// A server on a loopback port that takes posts to `path`, and what it was sent.
async fn http_server(path: &'static str) -> (Url, Got) {
    let (listener, port, got) = loopback().await;
    let kept = got.clone();
    let take = post(move |headers: HeaderMap, body: Bytes| async move {
        let token = headers
            .get("authorization")
            .map(|v| v.to_str().unwrap().to_owned());
        kept.tokens.lock().unwrap().extend(token);
        kept.bodies.lock().unwrap().push(body.to_vec());
    });
    let router = Router::new().route(path, take);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (
        Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap(),
        got,
    )
}

/// Has an auditor with `sinks` record one event of each type, then end its run. Then, how many
/// records it made.
async fn record_one_of_each(sinks: Vec<Arc<dyn AuditSink>>) -> usize {
    let clock = Arc::new(FakeClock::new(Timestamp::from_millis(1_765_359_000_123)));
    let auditor = Auditor::new(origin(), clock, sinks);
    auditor.begin();
    let about = about().unwrap();
    let events = one_of_each(&about);
    for event in &events {
        auditor.record(event);
    }
    let ended = tokio::task::spawn_blocking(move || auditor.flush(Duration::from_secs(10)));
    ended.await.unwrap();
    events.len()
}

/// The messages a syslog server `got`, each framed by its length.
fn syslog_messages(got: &Got) -> Vec<String> {
    let bytes = got.bodies.lock().unwrap().concat();
    let mut text = std::str::from_utf8(&bytes).unwrap();
    let mut messages = Vec::new();
    while let Some((length, rest)) = text.split_once(' ') {
        let length: usize = length.parse().unwrap();
        messages.push(rest[..length].to_owned());
        text = &rest[length..];
    }
    messages
}

#[tokio::test(flavor = "multi_thread")]
async fn every_type_of_record_reaches_syslog_and_a_collector() {
    let (port, syslog) = syslog_server(None).await;
    let (collector, otlp) = http_server("/v1/logs").await;
    let destinations = [
        AuditDestination::Syslog {
            host: "127.0.0.1".to_owned(),
            port,
            tls: false,
        },
        AuditDestination::Otlp(collector),
    ];
    let network = Network::new(&[], &[]).unwrap();
    let mut sinks = audit_sinks(&destinations.iter().collect::<Vec<_>>(), &network, None);
    let kept = Arc::new(RecordedAudit::default());
    sinks.push(kept.clone());
    let recorded = record_one_of_each(sinks).await;
    let lines = kept.lines();
    assert_eq!(lines.len(), recorded, "one of each type");

    let messages = syslog_messages(&syslog);
    let parsed = messages
        .iter()
        .map(|m| syslog_rfc5424::parse_message(m).unwrap());
    let parsed: Vec<_> = parsed.collect();
    assert!(
        parsed
            .iter()
            .all(|m| m.facility == SyslogFacility::LOG_AUDIT)
    );
    assert!(
        parsed
            .iter()
            .all(|m| m.appname.as_deref() == Some("qordia-runtime"))
    );
    let bodies: Vec<&str> = parsed.iter().map(|m| m.msg.as_str()).collect();
    assert_eq!(bodies, lines, "syslog");

    let requests = otlp.bodies.lock().unwrap().clone();
    let logs = requests.iter().flat_map(|body| {
        let request = ExportLogsServiceRequest::decode(body.as_slice()).unwrap();
        let scopes = request.resource_logs.into_iter().flat_map(|r| r.scope_logs);
        scopes
            .flat_map(|scope| scope.log_records)
            .collect::<Vec<_>>()
    });
    let bodies: Vec<String> = logs
        .map(|log| match log.body.unwrap().value.unwrap() {
            Value::StringValue(line) => line,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(bodies, lines, "OTLP");
}

#[tokio::test(flavor = "multi_thread")]
async fn records_are_posted_to_splunk_and_as_lines_with_their_tokens() {
    let (splunk, to_splunk) = http_server("/services/collector/event").await;
    let (collector, to_lines) = http_server("/in").await;
    let secrets = Arc::new(MemorySecrets::default());
    let entry = format!("endpoint:{}", splunk.origin().ascii_serialization());
    secrets.save(&entry, &"hec-token".into()).unwrap();
    let lines_at = collector.join("in").unwrap();
    let destinations = [
        AuditDestination::Splunk(splunk),
        AuditDestination::Lines(lines_at),
    ];
    let network = Network::new(&[], &[]).unwrap();
    let secrets: Arc<dyn SecretStore> = secrets;
    let refs: Vec<_> = destinations.iter().collect();
    let recorded = record_one_of_each(audit_sinks(&refs, &network, Some(&secrets))).await;

    let events = to_splunk.bodies.lock().unwrap().concat();
    let events = String::from_utf8(events).unwrap();
    let events: Vec<serde_json::Value> = events
        .lines()
        .map(|e| serde_json::from_str(e).unwrap())
        .collect();
    assert_eq!(events.len(), recorded);
    assert_eq!(events[0]["time"], 1_765_359_000.123);
    assert_eq!(events[0]["host"], "TEST-PC");
    assert_eq!(events[0]["event"]["type"], "policy.applied");
    let tokens = to_splunk.tokens.lock().unwrap().clone();
    assert!(!tokens.is_empty() && tokens.iter().all(|token| token == "Splunk hec-token"));

    let lines = to_lines.bodies.lock().unwrap().concat();
    assert_eq!(String::from_utf8(lines).unwrap().lines().count(), recorded);
    assert!(
        to_lines.tokens.lock().unwrap().is_empty(),
        "no token is kept for it"
    );
}

/// A CA as DER, and TLS that a server for `localhost` with a certificate it issued accepts with.
fn issued_for_localhost() -> (Vec<u8>, TlsAcceptor) {
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca.distinguished_name
        .push(DnType::CommonName, "Qordia Test CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca_key = KeyPair::generate().unwrap();
    let root = ca.self_signed(&ca_key).unwrap().der().to_vec();
    let mut server = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    server
        .distinguished_name
        .push(DnType::CommonName, "localhost");
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate().unwrap();
    let issued = server.signed_by(&key, &Issuer::new(ca, ca_key)).unwrap();
    let chain: Vec<CertificateDer<'static>> = vec![issued.der().clone()];
    let key = PrivateKeyDer::Pkcs8(key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    (root, TlsAcceptor::from(Arc::new(config)))
}

#[tokio::test(flavor = "multi_thread")]
async fn records_reach_a_syslog_server_over_tls_that_the_network_trusts() {
    let (root, tls) = issued_for_localhost();
    let (port, syslog) = syslog_server(Some(tls)).await;
    let destination = AuditDestination::Syslog {
        host: "localhost".to_owned(),
        port,
        tls: true,
    };
    let network = Network::new(&[&root], &[]).unwrap();
    let recorded = record_one_of_each(audit_sinks(&[&destination], &network, None)).await;
    assert_eq!(syslog_messages(&syslog).len(), recorded);
}
