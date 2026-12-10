//! Audit records sent beside the audit file, to the places machine policy names in `AuditSinks`
//! (ADR 0013).

mod formats;
mod syslog;

use core::time::Duration;
use std::sync::Arc;

use qordia_audit::{AuditSink, Sealed};
use qordia_auth::SecretStore;
use qordia_policy::AuditDestination;

use self::syslog::Syslog;
use crate::network::Network;
use crate::network::dial::authority;
use crate::otlp::PROTOBUF;
use crate::post::{self, Posting};
use crate::queue::Queued;

/// What logs call what these places get.
const RECORDS: &str = "audit records";

static OTLP_LOGS: Posting<Sealed> = Posting {
    kind: "OTLP",
    what: RECORDS,
    path: &["v1", "logs"],
    scheme: "Bearer",
    content_type: PROTOBUF,
    encode: formats::otlp_logs,
};

static SPLUNK: Posting<Sealed> = Posting {
    kind: "Splunk",
    what: RECORDS,
    path: &["services", "collector", "event"],
    scheme: "Splunk",
    content_type: "application/json",
    encode: formats::splunk,
};

static LINES: Posting<Sealed> = Posting {
    kind: "JSON lines",
    what: RECORDS,
    path: &[],
    scheme: "Bearer",
    content_type: "application/x-ndjson",
    encode: formats::lines,
};

impl AuditSink for Queued<Sealed> {
    fn send(&self, sealed: &Sealed) {
        self.take(sealed.clone());
    }

    fn end(&self) {
        self.end_run();
    }

    fn flush(&self, within: Duration) {
        self.wait(within);
    }
}

/// A sink for each place in `destinations`, reached over `network`, each sending with the token
/// `secrets` keep in the `endpoint:<origin>` entry for it, if any. Each sends from a thread of its
/// own, and none connects, nor reads its token, before the run's first record reaches it.
#[must_use]
pub fn audit_sinks(
    destinations: &[&AuditDestination],
    network: &Network,
    secrets: Option<&Arc<dyn SecretStore>>,
) -> Vec<Arc<dyn AuditSink>> {
    let sink = |destination: &&AuditDestination| -> Option<Arc<dyn AuditSink>> {
        let secrets = secrets.cloned();
        let queued = match destination {
            AuditDestination::Syslog { host, port, tls } => {
                let scheme = if *tls { "syslog+tls" } else { "syslog+tcp" };
                let tls = tls.then(|| network.tls());
                let place = Syslog::new(host, *port, tls, std::process::id());
                let name = format!("{scheme}://{}", authority(host, *port));
                Queued::spawn(name, RECORDS, place)
            }
            AuditDestination::Otlp(url) => post::spawn(network, url, &OTLP_LOGS, secrets)?,
            AuditDestination::Splunk(url) => post::spawn(network, url, &SPLUNK, secrets)?,
            AuditDestination::Lines(url) => post::spawn(network, url, &LINES, secrets)?,
        };
        Some(Arc::new(queued))
    };
    destinations.iter().filter_map(sink).collect()
}
