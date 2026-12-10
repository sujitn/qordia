//! Machine policy as a desk starts: reading it, and what it lets the desk open and run.

use std::io::ErrorKind;
use std::path::Path;

use qordia_audit::{Auditor, Event, Failure};
use qordia_core::{Classify, Limit};
use qordia_manifest::{LocalMode, Manifest, ModuleSource};
use qordia_policy::{ModuleOrigin, Policies, PolicyError, PolicySource};
use qordia_types::audit_event_v1::AuditPolicy;
use semver::Version;
use url::Url;

use crate::files::{file_url, real_file_url};
use crate::load::{Fetch, FetchError, LoadError, load_bytes};

/// Machine policy from `source`. What cannot be read is logged, and so is a computer that no
/// policy manages. [`admit_runtime`] then decides whether the runtime may start.
///
/// # Errors
///
/// [`PolicyError`] when policy is there but cannot be read.
pub fn read_policy(source: &impl PolicySource) -> Result<Policies, PolicyError> {
    let policies = Policies::parse(&source.read()?)?;
    for issue in policies.issues() {
        tracing::warn!(%issue, "machine policy has a setting that cannot be read");
    }
    if !policies.is_managed() {
        tracing::info!("no machine policy manages this computer");
    }
    Ok(policies)
}

/// The machine policy [`read_policy`] gave, if it lets a runtime at `version` start. `audit`
/// records the settings set, and why the runtime may not start if it may not.
///
/// # Errors
///
/// [`PolicyError`] when policy could not be read, or does not allow this version.
pub fn admit_runtime(
    read: Result<Policies, PolicyError>,
    version: &Version,
    audit: &Auditor,
) -> Result<Policies, PolicyError> {
    // No setting of policy that cannot be read applies.
    let none = || AuditPolicy {
        levels: Vec::new(),
        settings: Vec::new(),
        issues: None,
    };
    let policy = read.as_ref().map_or_else(|_| none(), Policies::audit);
    let admitted = read.and_then(|policies| policies.check_runtime(version).map(|()| policies));
    let refused = admitted.as_ref().err().map(|e| (e.code(), e.to_string()));
    let refused = refused.as_ref().map(|(code, reason)| Failure {
        code: *code,
        reason,
    });
    audit.record(&Event::PolicyApplied {
        policy: &policy,
        refused,
    });
    admitted
}

/// The `file:` URL of the manifest at `path`: its real path, with links followed, which policy
/// matches. Some volumes, such as RAM disks and some shared folders, cannot tell the real path:
/// there, the path as given, unless policy does not allow that place by itself.
pub(crate) fn local_url(path: &Path, policies: &Policies) -> Result<Url, LoadError> {
    let unreadable = |source| LoadError::Read {
        path: path.to_owned(),
        source,
    };
    let error = match real_file_url(path) {
        Ok(url) => return Ok(url),
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(unreadable(error)),
        Err(error) => error,
    };
    let given = file_url(path).map_err(unreadable)?;
    if policies.wants_signature(&given) {
        return Err(unreadable(error));
    }
    Ok(given)
}

/// The signature beside the manifest at `manifest`, such as `qordia.json.jws`, or `None` when
/// there is none: some servers, such as S3, answer 403 for a file that is not there.
pub(crate) async fn signature(
    manifest: &Url,
    fetch: &impl Fetch,
) -> Result<Option<Vec<u8>>, LoadError> {
    let mut url = manifest.clone();
    url.set_path(&format!("{}.jws", manifest.path()));
    match load_bytes(&url, Limit::SignatureBytes.max(), fetch).await {
        Ok(loaded) => Ok(Some(loaded.body)),
        Err(LoadError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(None),
        Err(LoadError::Fetch {
            source: FetchError::Status(403 | 404 | 410),
            ..
        }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Narrows the desk of `manifest` to what policy allows it to keep, and where.
pub(crate) fn admit(manifest: &mut Manifest, policies: &Policies) -> Result<(), PolicyError> {
    if let Some(remote) = &manifest.state().remote {
        policies.check_state_service(&remote.url)?;
    }
    if policies.local_mode(manifest.state().local) == LocalMode::Memory {
        manifest.keep_in_memory();
    }
    if let Some(grace) = policies.offline_grace() {
        manifest.limit_offline(grace);
    }
    Ok(())
}

/// Where the module listed as `source`, found in `folder`, comes from: a folder among the
/// runtime's own modules in `own` is one of them, and a pinned module comes from its `.tgz`
/// wherever it is unpacked.
pub(crate) fn origin<'a>(
    source: &'a ModuleSource,
    folder: &'a Url,
    own: Option<&Path>,
) -> ModuleOrigin<'a> {
    let own = own.and_then(|own| Url::from_directory_path(own).ok());
    match source {
        ModuleSource::Pinned { tarball, .. } => ModuleOrigin::Pinned(tarball),
        _ if own.is_some_and(|own| qordia_manifest::inside(&own, folder)) => ModuleOrigin::Own,
        ModuleSource::Remote(_) => ModuleOrigin::Remote(folder),
        ModuleSource::Folder(_) => ModuleOrigin::Folder,
        ModuleSource::Package(_) => ModuleOrigin::Package,
    }
}
