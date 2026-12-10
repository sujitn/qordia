//! The auditor of a run and the places its records go, and the collector its spans and metrics go
//! to.

use std::sync::Arc;

use qordia_adapter_audit::{AuditFile, Processes, origin};
use qordia_adapter_http::{
    Exporting, Network, Readings, audit_sinks, metrics_exporter, telemetry_exporter,
};
use qordia_adapter_keyring::OsKeyring;
use qordia_adapter_tauri::SystemClock;
use qordia_audit::{AuditSink, Auditor, Heartbeat, Origin, ROUND, Telemetry};
use qordia_auth::SecretStore;
use qordia_core::Timestamp;
use qordia_policy::{Policies, TelemetryPolicy};
use qordia_runtime::Runtime;

/// The auditor of this run, which started at `start`. It writes the audit file, in the audit
/// folder of the runtime, not of a desk, as policy may refuse a desk before it is known. It also
/// sends to the places `policies` name, over `network`, with the tokens `secrets` keep for them:
/// none if either is missing.
pub(crate) fn auditor<R: tauri::Runtime>(
    context: &tauri::Context<R>,
    start: Timestamp,
    policies: Option<&Policies>,
    network: Option<&Network>,
    secrets: Option<&Arc<OsKeyring>>,
) -> Auditor {
    let clock = Arc::new(SystemClock);
    let mut sinks: Vec<Arc<dyn AuditSink>> = Vec::new();
    if let Some(folder) = super::folders::local_folder(context, "audit", "no audit file is kept") {
        let file = AuditFile::new(folder, start, std::process::id());
        sinks.push(Arc::new(file));
    }
    if let (Some(policies), Some(network)) = (policies, network) {
        let destinations = policies.audit_destinations();
        sinks.extend(audit_sinks(&destinations, network, store(secrets).as_ref()));
    }
    let version = context.package_info().version.to_string();
    Auditor::new(origin(&version), clock, sinks)
}

/// Where the spans of the desk go, if `policy` wants traces: its collector, over `network`, with
/// the token `secrets` keep for it.
pub(crate) fn spans(
    policy: &TelemetryPolicy,
    network: &Network,
    secrets: &Arc<OsKeyring>,
) -> Option<Arc<dyn Telemetry>> {
    telemetry_exporter(policy, network, store(Some(secrets)).as_ref())
}

/// Sends the heartbeat of the desk that `runtime` runs, from what `origin` says of the runtime and
/// the computer, and the desk's readings and its processes' if `policy` wants metrics, to its
/// collector, over `network`, with the token `secrets` keep for it. It sends until the returned
/// [`Exporting`] is dropped.
pub(crate) fn metrics(
    runtime: &Arc<Runtime>,
    policy: &TelemetryPolicy,
    origin: &Origin,
    network: &Network,
    secrets: &Arc<OsKeyring>,
) -> Option<Exporting> {
    let webview = tauri::webview_version()
        .inspect_err(|error| tracing::warn!(%error, "cannot read the webview's version"))
        .ok();
    let heartbeat = Heartbeat {
        version: origin.service.version.clone(),
        webview,
        os: origin.machine.os.clone(),
    };
    let mut processes = Processes::new();
    let reading = Arc::clone(runtime);
    let readings = Readings {
        desk: runtime.manifest().desk_id().to_owned(),
        heartbeat,
        sample: Box::new(move |at| {
            let mut metrics = reading.gauges(at);
            let used = processes.as_mut().map(|processes| processes.sample(at));
            metrics.extend(used.into_iter().flatten());
            metrics
        }),
        clock: Arc::new(SystemClock),
        every: ROUND,
    };
    metrics_exporter(policy, network, store(Some(secrets)).as_ref(), readings)
}

/// `secrets` as the port the adapters take.
pub(crate) fn store(secrets: Option<&Arc<OsKeyring>>) -> Option<Arc<dyn SecretStore>> {
    secrets
        .cloned()
        .map(|keyring| keyring as Arc<dyn SecretStore>)
}
