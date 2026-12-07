//! Loading the manifest and the modules it lists: a local file is read here; a URL goes through
//! the `Fetch` port.

use std::collections::BTreeSet;
use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use qordia_core::{AppId, Limit};
use qordia_manifest::{
    INSPECTOR, Manifest, ManifestError, ModuleEntry, ModuleSource, NetworkRefusal, Permission,
};
use qordia_modules::{Listed, MANIFEST_FILE, Module, Registry};
use semver::Version;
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
    load_parsed(&location, fetch, qordia_manifest::parse).await
}

/// Reads or fetches the manifest at `location`, and checks it with `parse`.
async fn load_parsed<T>(
    location: &Url,
    fetch: &impl Fetch,
    parse: fn(&[u8], &Url) -> Result<T, ManifestError>,
) -> Result<T, LoadError> {
    let loaded = load_bytes(location, Limit::ManifestBytes.max(), fetch).await?;
    parse(&loaded.body, &loaded.url).map_err(|source| LoadError::Invalid {
        location: loaded.url.to_string(),
        source,
    })
}

/// Loads the modules `manifest` lists, for a runtime at `version`, and with `dev`, for a desk
/// started with `--dev`, Qordia's inspector after them: each one's `qordia-module.json`, from
/// its package, folder or URL, then the desk's registry of them. A package installed beside the
/// manifest comes first; otherwise one of the runtime's own, in the folder of its name in `own`,
/// such as `<own>/@qordia/dock`. A module that cannot be loaded, or that the registry refuses, is
/// left out, and the reasons are returned. A contribution the registry refuses is only logged.
pub async fn load_modules(
    manifest: &Manifest,
    version: &Version,
    fetch: &impl Fetch,
    own: Option<&Path>,
    dev: bool,
) -> (Registry, Vec<String>) {
    let inspector = if dev { inspector(manifest, own) } else { None };
    let entries: Vec<&ModuleEntry> = manifest.modules().iter().chain(&inspector).collect();
    // All at once, then all their icons at once, so a slow server holds the desk up for two
    // fetch timeouts at most.
    let loads = entries
        .iter()
        .map(|entry| load_module(manifest, entry, fetch, own));
    let loaded = futures_util::future::join_all(loads).await;
    let mut listed: Vec<Listed> = Vec::new();
    let mut left_out = Vec::new();
    for (entry, result) in entries.into_iter().zip(loaded) {
        let added = inspector.as_ref() == Some(entry);
        match result {
            // The desk lists one already, from a folder of its own say.
            Ok(module) if added && listed.iter().any(|l| l.module.id.clashes(&module.id)) => {}
            Ok(module) => listed.push(Listed {
                entry: entry.clone(),
                module,
            }),
            Err(error) => left_out.push(error.to_string()),
        }
    }
    let apps: Vec<AppId> = manifest.apps().iter().map(|app| app.id.clone()).collect();
    let (mut registry, problems) = Registry::build(listed, &apps, version);
    registry.set_icons(crate::icons::read_icons(&registry, fetch).await);
    for problem in problems {
        if problem.left_out {
            left_out.push(problem.to_string());
        } else {
            tracing::warn!(%problem, "the desk does without a module's contribution");
        }
    }
    (registry, left_out)
}

/// The inspector a desk started with `--dev` gets after the modules `manifest` lists: the
/// runtime's own, in `own`, with only `desk.inspect`. `None` when the desk lists the package, or
/// as many modules as it may.
fn inspector(manifest: &Manifest, own: Option<&Path>) -> Option<ModuleEntry> {
    let listed = manifest.modules();
    let package = ModuleSource::Package(INSPECTOR.to_owned());
    if listed.iter().any(|entry| entry.source == package) {
        return None;
    }
    if listed.len() >= Limit::Modules.max() {
        tracing::warn!("the desk lists as many modules as it may, so it has no inspector");
        return None;
    }
    let folder = own.map(|own| own.join(INSPECTOR))?;
    let folder = Url::from_directory_path(folder).ok()?;
    Some(ModuleEntry {
        source: ModuleSource::Folder(folder),
        permissions: Some(BTreeSet::from([Permission::DeskInspect])),
        ..ModuleEntry::package(INSPECTOR)
    })
}

async fn load_module(
    manifest: &Manifest,
    entry: &ModuleEntry,
    fetch: &impl Fetch,
    own: Option<&Path>,
) -> Result<Module, LoadError> {
    let mut location = match &entry.source {
        ModuleSource::Folder(folder) | ModuleSource::Remote(folder) => folder.clone(),
        ModuleSource::Package(name) => package_folder(manifest.location(), name, own)?,
    };
    location.set_path(&format!("{}{MANIFEST_FILE}", location.path()));
    load_parsed(&location, fetch, qordia_modules::parse).await
}

/// The folder of the npm package `name`: in the nearest `node_modules` above the folder of
/// `manifest` when that is a local file, or else in `own`. Package managers may link it from
/// elsewhere: the bundle server follows the link.
fn package_folder(manifest: &Url, name: &str, own: Option<&Path>) -> Result<Url, LoadError> {
    let missing = || LoadError::NoPackage {
        name: name.to_owned(),
    };
    let path = manifest.to_file_path().unwrap_or_default();
    // Not at the root of a drive, where on Windows any user may make folders.
    let mut folders = path
        .ancestors()
        .skip(1)
        .take_while(|folder| folder.parent().is_some());
    let installed = folders.find_map(|folder| {
        let package = folder.join("node_modules").join(name);
        package.is_dir().then_some(package)
    });
    let found = installed.or_else(|| own.map(|own| own.join(name)).filter(|p| p.is_dir()));
    Url::from_directory_path(found.ok_or_else(missing)?).map_err(|()| missing())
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

fn invalid(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, reason)
}

fn file_url(path: &Path) -> std::io::Result<Url> {
    let absolute = std::path::absolute(path)?;
    Url::from_file_path(&absolute)
        .map_err(|()| invalid("the path cannot be expressed as a file URL"))
}
