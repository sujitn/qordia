//! The auditor of a run and the places its records go, and the collector its spans go to.

use std::sync::Arc;

use qordia_adapter_audit::{AuditFile, origin};
use qordia_adapter_http::{Network, audit_sinks, telemetry_exporter};
use qordia_adapter_keyring::OsKeyring;
use qordia_adapter_tauri::SystemClock;
use qordia_audit::{AuditSink, Auditor, Telemetry};
use qordia_auth::SecretStore;
use qordia_core::Clock;
use qordia_policy::Policies;

/// The auditor of this run. It writes the audit file, in the audit folder of the runtime, not of a
/// desk, as policy may refuse a desk before it is known. It also sends to the places `policies`
/// name, over `network`, with the tokens `secrets` keep for them: none if either is missing.
pub(crate) fn auditor<R: tauri::Runtime>(
    context: &tauri::Context<R>,
    policies: Option<&Policies>,
    network: Option<&Network>,
    secrets: Option<&Arc<OsKeyring>>,
) -> Auditor {
    let clock = Arc::new(SystemClock);
    let mut sinks: Vec<Arc<dyn AuditSink>> = Vec::new();
    if let Some(folder) = super::folders::local_folder(context, "audit", "no audit file is kept") {
        let file = AuditFile::new(folder, clock.now(), std::process::id());
        sinks.push(Arc::new(file));
    }
    if let (Some(policies), Some(network)) = (policies, network) {
        let destinations = policies.audit_destinations();
        sinks.extend(audit_sinks(&destinations, network, store(secrets).as_ref()));
    }
    let version = context.package_info().version.to_string();
    Auditor::new(origin(&version), clock, sinks)
}

/// Where the spans of the desk go, if `policies` want traces: their collector, over `network`,
/// with the token `secrets` keep for it.
pub(crate) fn telemetry(
    policies: &Policies,
    network: &Network,
    secrets: &Arc<OsKeyring>,
) -> Option<Arc<dyn Telemetry>> {
    let policy = policies.telemetry()?;
    telemetry_exporter(&policy, network, store(Some(secrets)).as_ref())
}

/// `secrets` as the port the adapters take.
fn store(secrets: Option<&Arc<OsKeyring>>) -> Option<Arc<dyn SecretStore>> {
    secrets
        .cloned()
        .map(|keyring| keyring as Arc<dyn SecretStore>)
}
