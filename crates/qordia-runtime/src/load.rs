//! Loading the manifest: a local file is read here; a URL goes through the `Fetch` port.

use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use qordia_core::Limit;
use qordia_manifest::{Manifest, ManifestError, NetworkRefusal};
use url::Url;

use crate::startup::ManifestSource;

/// A fetched response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// The final URL, after redirects. Relative references resolve against it.
    pub url: Url,
    /// The body, at most the `max_bytes` asked for.
    pub body: Vec<u8>,
}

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

/// The `Fetch` port: an HTTP GET. `qordia-adapter-http` implements it.
pub trait Fetch: Send + Sync {
    /// GETs `url`. The implementation has a timeout, follows at most
    /// `qordia_core::Limit::Redirects` redirects, each to a URL that
    /// `qordia_manifest::check_network` accepts, and stops reading once the body passes
    /// `max_bytes`.
    fn fetch(
        &self,
        url: &Url,
        max_bytes: usize,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send;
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
    /// The manifest was read but is not valid.
    #[error("invalid manifest {location}\n{source}")]
    Invalid {
        /// Where it came from.
        location: String,
        /// Every problem found.
        source: ManifestError,
    },
}

/// Loads and checks the manifest from `source`. A file is read at most one byte past the
/// manifest size cap, so the cap is reported as a manifest problem without reading more.
/// Size, then encoding, then content are checked by `qordia_manifest::parse`.
///
/// # Errors
///
/// [`LoadError`] when the manifest cannot be read or fetched, or is invalid.
pub async fn load_manifest(
    source: &ManifestSource,
    fetch: &impl Fetch,
) -> Result<Manifest, LoadError> {
    let (bytes, location) = match source {
        ManifestSource::File(path) => {
            let read = read_capped(path).and_then(|bytes| Ok((bytes, file_url(path)?)));
            read.map_err(|source| LoadError::Read {
                path: path.clone(),
                source,
            })?
        }
        ManifestSource::Url { url, .. } => {
            let max = Limit::ManifestBytes.max();
            let fetched = fetch
                .fetch(url, max)
                .await
                .map_err(|source| LoadError::Fetch {
                    url: url.clone(),
                    source,
                })?;
            (fetched.body, fetched.url)
        }
    };
    qordia_manifest::parse(&bytes, &location).map_err(|source| LoadError::Invalid {
        location: location.to_string(),
        source,
    })
}

fn read_capped(path: &Path) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let cap = u64::try_from(Limit::ManifestBytes.max())
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::new();
    file.take(cap).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn file_url(path: &Path) -> std::io::Result<Url> {
    let absolute = std::path::absolute(path)?;
    Url::from_file_path(&absolute).map_err(|()| {
        let reason = "the path cannot be expressed as a file URL";
        std::io::Error::new(std::io::ErrorKind::InvalidInput, reason)
    })
}
