//! Reading local files with a cap on their size, and inside the folder they belong to.

use std::io::Read;
use std::path::{Path, PathBuf};

use url::Url;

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

/// The file `file` once links and junctions are followed, when it is in the folder `root`, which
/// is canonical: so that a link cannot lead out of the folder.
///
/// # Errors
///
/// When the file cannot be found, or is outside `root`.
pub fn inside(root: &Path, file: &Path) -> std::io::Result<PathBuf> {
    let real = file.canonicalize()?;
    if real.starts_with(root) {
        Ok(real)
    } else {
        Err(invalid("it is outside its folder"))
    }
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

pub(crate) fn invalid(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, reason)
}

/// The `file:` URL of the file at `path`, once links and junctions are followed.
pub(crate) fn real_file_url(path: &Path) -> std::io::Result<Url> {
    file_url(&path.canonicalize()?)
}

/// The `file:` URL of the file at `path`, as given.
pub(crate) fn file_url(path: &Path) -> std::io::Result<Url> {
    let absolute = std::path::absolute(path)?;
    Url::from_file_path(&absolute)
        .map_err(|()| invalid("the path cannot be expressed as a file URL"))
}
