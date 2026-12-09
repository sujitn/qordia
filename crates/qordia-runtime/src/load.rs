//! Loading the manifest and the modules it lists: a local file is read here; a URL goes through
//! the `Fetch` port.

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use qordia_auth::{SecretStore, SecretString};
use qordia_core::{AppId, Limit};
use qordia_manifest::{
    INSPECTOR, Manifest, ManifestError, ModuleEntry, ModuleSource, NetworkRefusal, Permission,
};
use qordia_modules::{Listed, Module, Registry};
use qordia_policy::{Policies, PolicyError};
use semver::Version;
use url::Url;

use crate::files::{ReadError, invalid, read_file};
use crate::folders::{from_folders, manifest_in, package_folders, refused};
use crate::pinned::unpack_pinned;
use crate::policy::{admit, local_url, signature};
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
    /// GETs `url`, sending `authorization`, if any, as its `Authorization`, but never to another
    /// origin after a redirect, and never into a log. The implementation has a timeout, which may
    /// grow with `max_bytes`, follows at most `qordia_core::Limit::Redirects` redirects, each to a
    /// URL that `qordia_manifest::check_network` accepts, and stops reading once the body passes
    /// `max_bytes`.
    fn fetch(
        &self,
        url: &Url,
        max_bytes: usize,
        authorization: Option<&SecretString>,
    ) -> impl Future<Output = Result<Fetched, FetchError>> + Send;
}

/// Where the desk finds modules on this computer.
#[derive(Clone, Copy, Debug)]
pub struct ModuleFolders<'a> {
    /// The runtime's own modules, each in the folder of its name, such as `<own>/@qordia/dock`.
    pub own: Option<&'a Path>,
    /// The desk's own folder for pinned modules, which [`crate::forget_unpinned`] tidies.
    pub pinned: Option<&'a Path>,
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

/// Loads and checks the manifest from `source`, as `policies` allow. Nothing is fetched from a
/// place where the desk could not open; its signature is fetched when policy wants one; and the
/// desk is judged by the URL it loaded from, after any redirect. A local manifest is matched on
/// its real path, with links followed, and its relative paths resolve against that. Encoding and
/// content are checked by `qordia_manifest::parse`, and the desk is narrowed to what policy
/// allows it to keep.
///
/// # Errors
///
/// [`LoadError`] when the manifest cannot be read or fetched, is too large, or is invalid, or
/// policy does not let it open.
pub async fn load_manifest(
    source: &ManifestSource,
    policies: &Policies,
    fetch: &impl Fetch,
) -> Result<Manifest, LoadError> {
    let location = match source {
        ManifestSource::File(path) => local_url(path, policies)?,
        ManifestSource::Url { url, .. } => url.clone(),
    };
    policies.may_open(&location)?;
    let loaded = load_bytes(&location, Limit::ManifestBytes.max(), fetch).await?;
    policies.may_open(&loaded.url)?;
    let signature = if policies.wants_signature(&loaded.url) {
        signature(&loaded.url, fetch).await?
    } else {
        None
    };
    policies.check_manifest(&loaded.url, &loaded.body, signature.as_deref())?;
    let mut manifest = parsed(&loaded, qordia_manifest::parse)?;
    admit(&mut manifest, policies)?;
    Ok(manifest)
}

fn parsed<T>(
    loaded: &Fetched,
    parse: fn(&[u8], &Url) -> Result<T, ManifestError>,
) -> Result<T, LoadError> {
    parse(&loaded.body, &loaded.url).map_err(|source| LoadError::Invalid {
        location: loaded.url.to_string(),
        source,
    })
}

/// Loads the modules `manifest` lists, for a runtime at `version`, and with `dev`, for a desk
/// started with `--dev`, Qordia's inspector after them: each one's `qordia-module.json`, from
/// its package, folder, URL or pinned `.tgz`, then the desk's registry of them. A package
/// installed beside the manifest comes first, then one of the runtime's own, in `folders`: the
/// first that `policies` let it come from. A pinned module is kept and unpacked in the desk's own
/// folder for them, if it has one, and its `.tgz` is fetched with the token `secrets` keep for its
/// registry, if any. A module that cannot be loaded, that `policies` do not allow, or that the
/// registry refuses, is left out, and the reasons are returned. A contribution the registry
/// refuses is only logged.
pub async fn load_modules(
    manifest: &Manifest,
    version: &Version,
    fetch: &impl Fetch,
    folders: ModuleFolders<'_>,
    dev: bool,
    policies: &Policies,
    secrets: &dyn SecretStore,
) -> (Registry, Vec<String>) {
    let inspector = if dev {
        inspector(manifest, folders.own)
    } else {
        None
    };
    let entries: Vec<&ModuleEntry> = manifest.modules().iter().chain(&inspector).collect();
    // All at once, then all their icons at once, so a slow server holds the desk up for two
    // fetch timeouts at most, more only while a large pinned module loads for the first time.
    let loads = entries
        .iter()
        .map(|entry| load_module(manifest, entry, fetch, folders, policies, secrets));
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

/// Loads the module `entry` names, and checks its id with `policies`: a pinned one from the folder
/// its `.tgz` is unpacked in, named by its `.tgz`, fetched with the token `secrets` keep for its
/// registry; any other from the first of its folders that `policies` let it come from.
async fn load_module(
    manifest: &Manifest,
    entry: &ModuleEntry,
    fetch: &impl Fetch,
    folders: ModuleFolders<'_>,
    policies: &Policies,
    secrets: &dyn SecretStore,
) -> Result<Module, LoadError> {
    let own = folders.own;
    let (loaded, named) = match &entry.source {
        ModuleSource::Pinned { tarball, integrity } => {
            let cache = folders.pinned;
            let folder = unpack_pinned(tarball, integrity, cache, fetch, policies, secrets).await?;
            let location = manifest_in(&folder);
            let loaded = load_bytes(&location, Limit::ManifestBytes.max(), fetch).await?;
            (loaded, tarball.clone())
        }
        ModuleSource::Folder(folder) | ModuleSource::Remote(folder) => {
            let folders = (folder.clone(), None);
            from_folders(folders, &entry.source, fetch, own, policies).await?
        }
        ModuleSource::Package(name) => {
            let folders = package_folders(manifest.location(), name, own)?;
            from_folders(folders, &entry.source, fetch, own, policies).await?
        }
    };
    let module = parsed(&loaded, qordia_modules::parse)?;
    policies
        .check_module(&module.id)
        .map_err(|source| refused(&named, source))?;
    Ok(module)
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
    load_with(url, max_bytes, fetch, None).await
}

/// As [`load_bytes`], sending `authorization` with a network fetch.
pub(crate) async fn load_with(
    url: &Url,
    max_bytes: usize,
    fetch: &impl Fetch,
    authorization: Option<&SecretString>,
) -> Result<Fetched, LoadError> {
    if url.scheme() != "file" {
        return fetch
            .fetch(url, max_bytes, authorization)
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
