//! Where a module loads from: the folders it may come from, and the checks on where it lands.

use std::path::{Path, PathBuf};

use qordia_core::Limit;
use qordia_manifest::ModuleSource;
use qordia_modules::MANIFEST_FILE;
use qordia_policy::{Policies, PolicyError};
use url::Url;

use crate::load::{Fetch, Fetched, LoadError, load_bytes};
use crate::policy::origin;

/// The `qordia-module.json` of the module listed as `source`, and the folder it loaded from after
/// any redirect: from the first of `folders` that `policies` let it come from, once they allow
/// where it loaded from.
pub(crate) async fn from_folders(
    (first, other): (Url, Option<Url>),
    source: &ModuleSource,
    fetch: &impl Fetch,
    own: Option<&Path>,
    policies: &Policies,
) -> Result<(Fetched, Url), LoadError> {
    let admits = |folder: &Url| policies.check_module_origin(origin(source, folder, own));
    let folder = match (admits(&first), other) {
        (Ok(()), _) => first,
        (Err(_), Some(other)) if admits(&other).is_ok() => other,
        (Err(source), _) => return Err(refused(&first, source)),
    };
    let loaded = load_bytes(&manifest_in(&folder), Limit::ManifestBytes.max(), fetch).await?;
    let landed = folder_of(&loaded.url);
    admits(&landed).map_err(|source| refused(&landed, source))?;
    Ok((loaded, landed))
}

/// The `qordia-module.json` in `folder`.
pub(crate) fn manifest_in(folder: &Url) -> Url {
    let mut location = folder.clone();
    location.set_path(&format!("{}{MANIFEST_FILE}", location.path()));
    location
}

/// The folder of the file at `url`.
fn folder_of(url: &Url) -> Url {
    let mut folder = url.clone();
    let path = url.path();
    let end = path.rfind('/').map_or(0, |slash| slash + 1);
    folder.set_path(path.get(..end).unwrap_or_default());
    folder.set_query(None);
    folder.set_fragment(None);
    folder
}

/// Why the module at `folder` may not run.
pub(crate) fn refused(folder: &Url, source: PolicyError) -> LoadError {
    LoadError::ModuleRefused {
        location: folder.to_string(),
        source,
    }
}

/// The folders of the npm package `name`, the one the desk prefers first: in the nearest
/// `node_modules` above the folder of `manifest` when that is a local file, and in `own`. Package
/// managers may link it from elsewhere: the bundle server follows the link.
pub(crate) fn package_folders(
    manifest: &Url,
    name: &str,
    own: Option<&Path>,
) -> Result<(Url, Option<Url>), LoadError> {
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
    let own = own.map(|own| own.join(name)).filter(|p| p.is_dir());
    let url = |folder: PathBuf| Url::from_directory_path(folder).map_err(|()| missing());
    match (installed, own) {
        (Some(installed), own) => Ok((url(installed)?, own.map(url).transpose()?)),
        (None, Some(own)) => Ok((url(own)?, None)),
        (None, None) => Err(missing()),
    }
}
