//! What happened, typed. Only a reason is free text.

use qordia_core::{AppId, ErrorCode, InstanceId};
use qordia_manifest::ModuleSource;
use qordia_types::audit_event_v1::{AuditPolicy, AuditType};
use qordia_types::state_v1::{DocumentKind, DocumentScope};
use url::Url;

/// An app's instance or a module: what a refused call came from.
#[derive(Clone, Copy, Debug)]
pub enum Caller<'a> {
    /// An app's instance.
    App(&'a AppId, &'a InstanceId),
    /// A module, by its id.
    Module(&'a str),
}

impl<'a> Caller<'a> {
    /// The id of its app or module.
    #[must_use]
    pub fn id(self) -> &'a str {
        match self {
            Self::App(app, _) => app.as_str(),
            Self::Module(id) => id,
        }
    }
}

/// Why something failed: what kind of failure, and Qordia's explanation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure<'a> {
    /// What kind.
    pub code: ErrorCode,
    /// Why, which may hold secrets: the record has them redacted.
    pub reason: &'a str,
}

/// A document's place in a storage service.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    /// Whose documents.
    pub scope: DocumentScope,
    /// What kind.
    pub kind: DocumentKind,
    /// The document's key.
    pub key: &'a str,
}

/// Something Qordia did that IT may have to account for.
#[derive(Clone, Debug)]
pub enum Event<'a> {
    /// The machine policy the runtime started with, or, with `refused`, why it would not start.
    PolicyApplied {
        /// The settings set, as `qordia_policy::Policies::audit` gives them.
        policy: &'a AuditPolicy,
        /// Why policy stopped the runtime, if it did.
        refused: Option<Failure<'a>>,
    },
    /// The desk's manifest was loaded, and checked against its signature if it had one.
    ManifestLoaded {
        /// Where from.
        url: &'a Url,
        /// The `kid` of the key that signed it.
        signed_by: Option<&'a str>,
    },
    /// The desk's manifest was refused, by policy or because it is not valid.
    ManifestRejected {
        /// Where from, when that was known.
        url: Option<&'a Url>,
        /// Why.
        why: Failure<'a>,
    },
    /// A module was loaded.
    ModuleLoaded {
        /// Its id.
        id: &'a str,
        /// Its version.
        version: &'a str,
        /// Where the desk lists it.
        from: &'a ModuleSource,
    },
    /// A module was refused.
    ModuleRejected {
        /// Its id, once its manifest was read.
        id: Option<&'a str>,
        /// Where the desk lists it.
        from: &'a ModuleSource,
        /// Why.
        why: Failure<'a>,
    },
    /// The user signed in: who is the desk's [`Context`](crate::Context).
    SignedIn,
    /// The user signed out.
    SignedOut,
    /// The session locked, waiting for the user to sign in again.
    SessionLocked,
    /// The session expired.
    SessionExpired,
    /// A call was refused, as its caller lacks the permission it needs.
    PermissionDenied {
        /// Who called.
        caller: Caller<'a>,
        /// The call.
        command: &'a str,
        /// The permission it needs, when one would allow it.
        needs: Option<&'a str>,
        /// Why.
        reason: &'a str,
    },
    /// An app's instance started.
    AppLaunched(&'a AppId, &'a InstanceId),
    /// An app's instance closed.
    AppClosed(&'a AppId, &'a InstanceId),
    /// A bridge client connected as an app.
    BridgeConnected(&'a AppId),
    /// A bridge client was refused.
    BridgeRejected {
        /// The app it claimed to be, if any.
        app: Option<&'a AppId>,
        /// Why.
        why: Failure<'a>,
    },
    /// A team workspace was published.
    WorkspacePublished {
        /// Its name.
        name: &'a str,
    },
    /// The runtime was updated.
    UpdateApplied {
        /// The version that ran.
        from: &'a str,
        /// The version it runs now.
        to: &'a str,
    },
    /// A runtime update was refused.
    UpdateRejected {
        /// The version that runs.
        from: &'a str,
        /// The version offered.
        to: &'a str,
        /// Why.
        why: Failure<'a>,
    },
    /// A storage service wrote a document.
    StorageWritten(Place<'a>),
    /// A storage service deleted a document.
    StorageDeleted(Place<'a>),
    /// A storage service refused a request. It gives no reason, which only Qordia's runtime can
    /// redact.
    StorageRefused {
        /// The place asked for, if the request names one.
        place: Option<Place<'a>>,
        /// What kind of refusal.
        code: ErrorCode,
    },
}

impl Event<'_> {
    /// Its type.
    #[must_use]
    pub const fn kind(&self) -> AuditType {
        match self {
            Self::PolicyApplied { .. } => AuditType::PolicyApplied,
            Self::ManifestLoaded { .. } => AuditType::ManifestLoaded,
            Self::ManifestRejected { .. } => AuditType::ManifestRejected,
            Self::ModuleLoaded { .. } => AuditType::ModuleLoaded,
            Self::ModuleRejected { .. } => AuditType::ModuleRejected,
            Self::SignedIn => AuditType::AuthSignIn,
            Self::SignedOut => AuditType::AuthSignOut,
            Self::SessionLocked => AuditType::AuthSessionLocked,
            Self::SessionExpired => AuditType::AuthSessionExpired,
            Self::PermissionDenied { .. } => AuditType::PermissionDenied,
            Self::AppLaunched(..) => AuditType::AppLaunched,
            Self::AppClosed(..) => AuditType::AppClosed,
            Self::BridgeConnected(_) => AuditType::BridgeConnected,
            Self::BridgeRejected { .. } => AuditType::BridgeRejected,
            Self::WorkspacePublished { .. } => AuditType::WorkspacePublished,
            Self::UpdateApplied { .. } => AuditType::UpdateApplied,
            Self::UpdateRejected { .. } => AuditType::UpdateRejected,
            Self::StorageWritten(_) => AuditType::StorageWritten,
            Self::StorageDeleted(_) => AuditType::StorageDeleted,
            Self::StorageRefused { .. } => AuditType::StorageRefused,
        }
    }

    /// What kind of failure it was, and why, if it failed.
    #[must_use]
    pub const fn failure(&self) -> Option<(ErrorCode, Option<&str>)> {
        match *self {
            Self::PolicyApplied {
                refused: Some(Failure { code, reason }),
                ..
            }
            | Self::ManifestRejected {
                why: Failure { code, reason },
                ..
            }
            | Self::ModuleRejected {
                why: Failure { code, reason },
                ..
            }
            | Self::BridgeRejected {
                why: Failure { code, reason },
                ..
            }
            | Self::UpdateRejected {
                why: Failure { code, reason },
                ..
            } => Some((code, Some(reason))),
            Self::PermissionDenied { reason, .. } => {
                Some((ErrorCode::PermissionDenied, Some(reason)))
            }
            Self::StorageRefused { code, .. } => Some((code, None)),
            Self::PolicyApplied { refused: None, .. }
            | Self::ManifestLoaded { .. }
            | Self::ModuleLoaded { .. }
            | Self::SignedIn
            | Self::SignedOut
            | Self::SessionLocked
            | Self::SessionExpired
            | Self::AppLaunched(..)
            | Self::AppClosed(..)
            | Self::BridgeConnected(_)
            | Self::WorkspacePublished { .. }
            | Self::UpdateApplied { .. }
            | Self::StorageWritten(_)
            | Self::StorageDeleted(_) => None,
        }
    }

    /// What makes records of its type the same, for counting repeats: what it is about, and for a
    /// refused call, the call. A bridge client that was refused is not trusted to say what it is.
    pub(crate) fn sameness(&self) -> (&str, &str) {
        match *self {
            Self::PermissionDenied {
                caller, command, ..
            } => (caller.id(), command),
            Self::AppLaunched(app, _) | Self::AppClosed(app, _) | Self::BridgeConnected(app) => {
                (app.as_str(), "")
            }
            Self::ModuleLoaded { id, .. } | Self::ModuleRejected { id: Some(id), .. } => (id, ""),
            // A module whose manifest was not read is the one listed at `from`.
            Self::ModuleRejected { id: None, from, .. } => (listed(from), ""),
            Self::WorkspacePublished { name } => (name, ""),
            Self::StorageWritten(place)
            | Self::StorageDeleted(place)
            | Self::StorageRefused {
                place: Some(place), ..
            } => (place.key, ""),
            Self::PolicyApplied { .. }
            | Self::ManifestLoaded { .. }
            | Self::ManifestRejected { .. }
            | Self::SignedIn
            | Self::SignedOut
            | Self::SessionLocked
            | Self::SessionExpired
            | Self::BridgeRejected { .. }
            | Self::UpdateApplied { .. }
            | Self::UpdateRejected { .. }
            | Self::StorageRefused { place: None, .. } => ("", ""),
        }
    }
}

/// The package or URL the desk lists a module as.
fn listed(from: &ModuleSource) -> &str {
    match from {
        ModuleSource::Package(name) => name,
        ModuleSource::Folder(url) | ModuleSource::Remote(url) => url.as_str(),
        ModuleSource::Pinned { tarball, .. } => tarball.as_str(),
    }
}
