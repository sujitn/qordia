//! Audit records sent beside the audit file, to the places machine policy names in `AuditSinks`
//! (ADR 0013).

mod formats;
mod post;
mod queue;
mod syslog;

use core::time::Duration;
use std::sync::Arc;

use qordia_audit::AuditSink;
use qordia_auth::SecretStore;
use qordia_policy::AuditDestination;

use self::post::Format;
use self::queue::Queued;
use self::syslog::Syslog;
use crate::network::Network;
use crate::network::dial::authority;

/// The longest a place may take to connect, or to answer at all.
const SILENCE: Duration = Duration::from_secs(5);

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
                Queued::spawn(format!("{scheme}://{}", authority(host, *port)), place)
            }
            AuditDestination::Otlp(url) => post::spawn(network, url, Format::Otlp, secrets)?,
            AuditDestination::Splunk(url) => post::spawn(network, url, Format::Splunk, secrets)?,
            AuditDestination::Lines(url) => post::spawn(network, url, Format::Lines, secrets)?,
        };
        Some(Arc::new(queued))
    };
    destinations.iter().filter_map(sink).collect()
}
