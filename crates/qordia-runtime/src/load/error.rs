//! Why loading failed.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::Duration;

use qordia_core::{Classify, ErrorCode};
use qordia_manifest::{ManifestError, NetworkRefusal};
use qordia_policy::PolicyError;
use url::Url;

/// Why a fetch failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The connection or request failed.
    #[error("the request failed: {0}")]
    Failed(String),
    /// The server answered with an error status.
    #[error("the server answered with status {0}")]
    Status(u16),
    /// No complete answer in time.
    #[error("no answer within {0:?}")]
    Timeout(Duration),
    /// The body is larger than allowed.
    #[error("the response is larger than {0} bytes")]
    TooLarge(usize),
    /// The URL may not be loaded.
    #[error(transparent)]
    NotAllowed(#[from] NetworkRefusal),
    /// A redirect to a URL that may not be loaded, or too many redirects.
    #[error("refused redirect: {0}")]
    Redirect(String),
}

/// Why the manifest could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// The file could not be read.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
    /// The URL could not be fetched.
    #[error("cannot fetch {url}: {source}")]
    Fetch {
        /// The URL.
        url: Url,
        /// Why.
        source: FetchError,
    },
    /// The file or response is larger than allowed.
    #[error("{location} is larger than {max} bytes")]
    TooLarge {
        /// Where it came from.
        location: Url,
        /// The cap.
        max: usize,
    },
    /// A module's npm package is not installed where the desk can find it, nor one of the
    /// runtime's own.
    #[error(
        "`{name}` is not in a node_modules folder above the desk's manifest, nor one of the runtime's own modules; a desk from a URL lists its other modules by URL"
    )]
    NoPackage {
        /// The package.
        name: String,
    },
    /// The manifest was read but is not valid.
    #[error("invalid manifest {location}\n{source}")]
    Invalid {
        /// Where it came from.
        location: String,
        /// Every problem found.
        source: ManifestError,
    },
    /// Machine policy does not let the desk open.
    #[error(transparent)]
    Refused(#[from] PolicyError),
    /// Machine policy does not let a module run.
    #[error("the module at {location} may not run: {source}")]
    ModuleRefused {
        /// Its folder.
        location: String,
        /// Why.
        source: PolicyError,
    },
    /// A module's `.tgz` does not match the integrity that pins it.
    #[error("{location} is not the module the desk pins: it does not match its integrity")]
    Tampered {
        /// The `.tgz`.
        location: Url,
    },
    /// A module's `.tgz` could not be unpacked.
    #[error("cannot unpack the module {location}: {reason}")]
    Unpack {
        /// The `.tgz`.
        location: Url,
        /// Why.
        reason: String,
    },
}

impl Classify for FetchError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Status(404 | 410) => ErrorCode::NotFound,
            Self::Status(401) => ErrorCode::Unauthenticated,
            Self::Status(403) | Self::NotAllowed(_) | Self::Redirect(_) => {
                ErrorCode::PermissionDenied
            }
            Self::Status(_) | Self::Failed(_) => ErrorCode::Unavailable,
            Self::Timeout(_) => ErrorCode::Timeout,
            Self::TooLarge(_) => ErrorCode::LimitExceeded,
        }
    }
}

impl Classify for LoadError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Read { source, .. } if source.kind() == ErrorKind::NotFound => {
                ErrorCode::NotFound
            }
            Self::NoPackage { .. } => ErrorCode::NotFound,
            Self::Read { .. } => ErrorCode::Unavailable,
            Self::Fetch { source, .. } => source.code(),
            Self::TooLarge { .. } => ErrorCode::LimitExceeded,
            Self::Invalid { .. } | Self::Tampered { .. } | Self::Unpack { .. } => {
                ErrorCode::InvalidInput
            }
            Self::Refused(error) | Self::ModuleRefused { source: error, .. } => error.code(),
        }
    }
}
