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
    /// The file or response is larger than allowed.
    #[error("{location} is larger than {max} bytes")]
    TooLarge {
        /// Where it came from.
        location: Url,
        /// The cap.
        max: usize,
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

/// Loads and checks the manifest from `source`. Encoding and content are checked by
/// `qordia_manifest::parse`.
///
/// # Errors
///
/// [`LoadError`] when the manifest cannot be read or fetched, is too large, or is invalid.
pub async fn load_manifest(
    source: &ManifestSource,
    fetch: &impl Fetch,
) -> Result<Manifest, LoadError> {
    let location = match source {
        ManifestSource::File(path) => file_url(path).map_err(|source| LoadError::Read {
            path: path.clone(),
            source,
        })?,
        ManifestSource::Url { url, .. } => url.clone(),
    };
    let loaded = load_bytes(&location, Limit::ManifestBytes.max(), fetch).await?;
    qordia_manifest::parse(&loaded.body, &loaded.url).map_err(|source| LoadError::Invalid {
        location: loaded.url.to_string(),
        source,
    })
}

/// Reads a `file:` URL, or fetches a network URL through `fetch`, refusing anything over
/// `max_bytes`. A file is read at most one byte past the cap.
///
/// # Errors
///
/// [`LoadError`] when the bytes cannot be read or fetched, or are too large.
pub async fn load_bytes(
    url: &Url,
    max_bytes: usize,
    fetch: &impl Fetch,
) -> Result<Fetched, LoadError> {
    if url.scheme() != "file" {
        return fetch
            .fetch(url, max_bytes)
            .await
            .map_err(|source| LoadError::Fetch {
                url: url.clone(),
                source,
            });
    }
    let path = url.to_file_path().map_err(|()| LoadError::Read {
        path: PathBuf::from(url.path()),
        source: invalid("the URL names no local file"),
    })?;
    let body = read_file(&path, max_bytes).map_err(|error| match error {
        ReadError::Io(source) => LoadError::Read { path, source },
        ReadError::TooLarge { max } => LoadError::TooLarge {
            location: url.clone(),
            max,
        },
    })?;
    Ok(Fetched {
        url: url.clone(),
        body,
    })
}

/// Why [`read_file`] failed.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The file could not be opened or read, or is not a regular file.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The file is larger than allowed.
    #[error("the file is larger than {max} bytes")]
    TooLarge {
        /// The cap.
        max: usize,
    },
}

/// Reads a regular file of at most `max_bytes`. The size is checked before reading, and the
/// read stops one byte past the cap in case the file grows meanwhile.
///
/// # Errors
///
/// [`ReadError::Io`] when the file cannot be read or is not a regular file, and
/// [`ReadError::TooLarge`] when it is larger than `max_bytes`.
pub fn read_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>, ReadError> {
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(invalid("not a regular file").into());
    }
    let too_large = ReadError::TooLarge { max: max_bytes };
    let len = usize::try_from(metadata.len()).unwrap_or(usize::MAX);
    if len > max_bytes {
        return Err(too_large);
    }
    let mut body = Vec::with_capacity(len);
    let cap = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    file.take(cap).read_to_end(&mut body)?;
    if body.len() > max_bytes {
        return Err(too_large);
    }
    Ok(body)
}

fn invalid(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, reason)
}

fn file_url(path: &Path) -> std::io::Result<Url> {
    let absolute = std::path::absolute(path)?;
    Url::from_file_path(&absolute)
        .map_err(|()| invalid("the path cannot be expressed as a file URL"))
}
