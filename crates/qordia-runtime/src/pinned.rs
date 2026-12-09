//! Modules pinned by their integrity: each one's `.tgz` is checked against its hash on every start
//! and unpacked afresh, so that nothing changed since, on the server or on this computer, runs.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use flate2::bufread::GzDecoder;
use qordia_auth::{ExposeSecret as _, SecretStore, SecretString, registry_entry};
use qordia_core::Limit;
use qordia_manifest::{Integrity, Manifest, ModuleSource};
use qordia_permissions::is_plain_name;
use qordia_policy::{ModuleOrigin, Policies};
use tar::EntryType;
use url::Url;

use crate::files::read_file;
use crate::folders::refused;
use crate::load::{Fetch, LoadError, load_with};

/// Most files and folders [`forget_unpinned`] removes at once.
const FORGOTTEN: usize = 64;

/// The folder in `cache` where the module pinned to `tarball` by `integrity` is unpacked for this
/// process, so that starting a desk that runs already changes nothing it uses. `policies` must
/// allow the `.tgz` where the desk lists it, and where it loads from after any redirect. The copy
/// of it kept in `cache` is used while it matches; otherwise it is loaded again, with the token
/// `secrets` keep for its registry, if any.
pub(crate) async fn unpack_pinned(
    tarball: &Url,
    integrity: &Integrity,
    cache: Option<&Path>,
    fetch: &impl Fetch,
    policies: &Policies,
    secrets: &dyn SecretStore,
) -> Result<Url, LoadError> {
    let admits = |url: &Url| {
        let origin = ModuleOrigin::Pinned(url);
        policies
            .check_module_origin(origin)
            .map_err(|source| refused(url, source))
    };
    admits(tarball)?;
    let failed = |reason: &str| LoadError::Unpack {
        location: tarball.clone(),
        reason: reason.to_owned(),
    };
    let cache = cache.ok_or_else(|| failed("there is no folder for local data to unpack it in"))?;
    let [copy, folder] = names(&integrity.key()).map(|name| cache.join(name));
    let bytes = match read_file(&copy, Limit::ModuleBytes.max()) {
        Ok(bytes) if integrity.matches(&bytes) => bytes,
        _ => load_pinned(tarball, integrity, &copy, fetch, secrets, admits).await?,
    };
    unpack(&bytes, &folder).map_err(|reason| failed(&reason))?;
    Url::from_directory_path(&folder).map_err(|()| failed("its folder has no URL"))
}

/// The names in the cache of what belongs to the module whose integrity has `key`: the copy of its
/// `.tgz`, and the folder this process unpacks it in.
fn names(key: &str) -> [String; 2] {
    [
        format!("{key}.tgz"),
        format!("{key}-{}", std::process::id()),
    ]
}

/// What removes from `cache` what no module of `manifest` pins any more, and what other processes
/// unpacked, some of it each time. Only the desk that runs should run it, once it is sure to, and
/// away from the thread that shows its windows.
pub fn forget_unpinned(manifest: &Manifest, cache: &Path) -> impl FnOnce() + Send + 'static {
    let kept: Vec<String> = manifest
        .modules()
        .iter()
        .filter_map(|entry| match &entry.source {
            ModuleSource::Pinned { integrity, .. } => Some(integrity.key()),
            _ => None,
        })
        .flat_map(|key| names(&key))
        .collect();
    let cache = cache.to_owned();
    move || {
        let Ok(items) = fs::read_dir(&cache) else {
            return;
        };
        let unkept = items
            .flatten()
            .filter(|item| !kept.iter().any(|kept| item.file_name() == kept.as_str()));
        for item in unkept.take(FORGOTTEN) {
            let path = item.path();
            let removed = match item.file_type() {
                Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
                _ => fs::remove_file(&path),
            };
            if let Err(error) = removed {
                tracing::warn!(%error, path = %path.display(), "cannot remove a module no longer pinned");
            }
        }
    }
}

/// The `Authorization` for the registry that serves `tarball` over https, from the token `secrets`
/// keep in its [`registry_entry`]. A token alone goes as `Bearer`, and a whole `Basic …` or
/// `Bearer …` value as it is. When the token cannot be read, the `.tgz` is fetched without it.
fn registry_authorization(tarball: &Url, secrets: &dyn SecretStore) -> Option<SecretString> {
    if tarball.scheme() != "https" {
        return None;
    }
    let entry = registry_entry(&tarball.origin().ascii_serialization());
    let kept = secrets.load(&entry).unwrap_or_else(|error| {
        tracing::warn!(%error, entry, "cannot read a registry's token, so the module is fetched without it");
        None
    })?;
    let token = kept.expose_secret().trim();
    if token.is_empty() {
        return None;
    }
    let whole = token.split_once(' ').is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("basic") || scheme.eq_ignore_ascii_case("bearer")
    });
    Some(if whole {
        token.into()
    } else {
        format!("Bearer {token}").into()
    })
}

/// The `.tgz` at `tarball`, fetched with the token `secrets` keep for its registry, if any, once
/// `admits` allows where it loaded from and it matches `integrity`, keeping a copy at `copy`.
async fn load_pinned(
    tarball: &Url,
    integrity: &Integrity,
    copy: &Path,
    fetch: &impl Fetch,
    secrets: &dyn SecretStore,
    admits: impl Fn(&Url) -> Result<(), LoadError>,
) -> Result<Vec<u8>, LoadError> {
    let authorization = registry_authorization(tarball, secrets);
    let most = Limit::ModuleBytes.max();
    let loaded = load_with(tarball, most, fetch, authorization.as_ref()).await?;
    admits(&loaded.url)?;
    if !integrity.matches(&loaded.body) {
        return Err(LoadError::Tampered {
            location: tarball.clone(),
        });
    }
    let kept = copy
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(copy, &loaded.body));
    if let Err(error) = kept {
        tracing::warn!(%error, copy = %copy.display(), "cannot keep a copy of a module's .tgz");
    }
    Ok(loaded.body)
}

/// Unpacks the `.tgz` `bytes` into `folder`, emptied first: only files and folders, each inside
/// it, within the limits on their number and size.
fn unpack(bytes: &[u8], folder: &Path) -> Result<(), String> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(cannot(folder, &error));
        }
        _ => fs::create_dir_all(folder).map_err(|error| cannot(folder, &error))?,
    }
    let most = Limit::ModuleBytes.max();
    // A byte past the most, to tell a .tgz that unpacks to more from one that reaches it.
    let cap = u64::try_from(most).map_or(u64::MAX, |most| most.saturating_add(1));
    let mut archive = tar::Archive::new(GzDecoder::new(bytes).take(cap));
    let unpacked = unpack_entries(&mut archive, folder);
    if archive.into_inner().limit() == 0 {
        return Err(format!("it unpacks to more than {most} bytes"));
    }
    unpacked
}

/// Writes the files and folders of `archive` into `folder`.
fn unpack_entries(archive: &mut tar::Archive<impl Read>, folder: &Path) -> Result<(), String> {
    let entries = archive.entries().map_err(|error| error.to_string())?;
    let files = Limit::ModuleFiles.max();
    for (count, entry) in entries.take(files.saturating_add(1)).enumerate() {
        if count == files {
            return Err(format!("it holds more than {files} files and folders"));
        }
        let mut entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.header().entry_type();
        let raw = entry.path_bytes();
        let path = match entry_path(&raw)? {
            Some(path) => path,
            // The folder that holds the rest, and what describes the whole archive.
            None if kind.is_dir() || kind == EntryType::XGlobalHeader => continue,
            None => {
                return Err(format!(
                    "`{}` is not in a folder, as a module's .tgz holds its files, as npm packs them",
                    raw.escape_ascii()
                ));
            }
        };
        if !matches!(
            kind,
            EntryType::Directory | EntryType::Regular | EntryType::Continuous
        ) {
            let path = path.display();
            return Err(format!(
                "{path} is a {kind:?}, and a module holds only files and folders"
            ));
        }
        write_entry(&mut entry, &folder.join(&path)).map_err(|error| cannot(folder, &error))?;
    }
    Ok(())
}

fn cannot(folder: &Path, error: &io::Error) -> String {
    format!("cannot unpack it into {}: {error}", folder.display())
}

/// Writes a file or folder of a `.tgz` at `target`.
fn write_entry(entry: &mut tar::Entry<'_, impl Read>, target: &Path) -> io::Result<()> {
    if entry.header().entry_type().is_dir() {
        return fs::create_dir_all(target);
    }
    target.parent().map_or(Ok(()), fs::create_dir_all)?;
    let written = io::copy(entry, &mut fs::File::create(target)?)?;
    if written == entry.size() {
        Ok(())
    } else {
        let short = "the .tgz ends too soon";
        Err(io::Error::new(io::ErrorKind::UnexpectedEof, short))
    }
}

/// Where an entry of a `.tgz` goes in the folder it is unpacked in: its path without the folder
/// that holds the rest, which npm names `package`, or `None` for a path with no folder.
fn entry_path(raw: &[u8]) -> Result<Option<PathBuf>, String> {
    let not_plain = || {
        let problem = "is not a path inside the module whose every part is a plain name";
        format!("`{}` {problem}", raw.escape_ascii())
    };
    Limit::BundlePathBytes
        .check(raw.len())
        .map_err(|_| not_plain())?;
    let text = std::str::from_utf8(raw).map_err(|_| not_plain())?;
    let mut parts = text.strip_suffix('/').unwrap_or(text).split('/');
    parts.next();
    let mut path = PathBuf::new();
    for part in parts {
        if !is_plain_name(part) {
            return Err(not_plain());
        }
        path.push(part);
    }
    Ok((!path.as_os_str().is_empty()).then_some(path))
}

#[cfg(test)]
mod tests {
    use std::path::Component;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use proptest::prelude::*;

    use super::*;

    fn builder() -> tar::Builder<GzEncoder<Vec<u8>>> {
        tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()))
    }

    /// A `.tgz` of `files`, each at its path as given, which may be anything.
    fn tgz(files: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut builder = builder();
        for (path, data) in files {
            let mut header = tar::Header::new_gnu();
            header.as_old_mut().name[..path.len()].copy_from_slice(path);
            header.set_entry_type(EntryType::Regular);
            header.set_size(u64::try_from(data.len()).unwrap());
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn a_module_holds_only_files_and_folders_inside_it() {
        let folder = tempfile::tempdir().unwrap();
        let into = folder.path().join("m");
        let refused = |tgz: Vec<u8>| unpack(&tgz, &into).unwrap_err();
        let mut link = builder();
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        link.append_link(&mut header, "package/link.js", "../../evil.js")
            .unwrap();
        let link = refused(link.into_inner().unwrap().finish().unwrap());
        assert_eq!(
            link,
            "link.js is a Symlink, and a module holds only files and folders"
        );
        for path in [
            &b"package/../evil.js"[..],
            b"package/a/../../evil.js",
            b"package/C:/evil.js",
            b"package/a\\..\\evil.js",
            b"package/con.js",
            b"package/x. ",
        ] {
            let error = refused(tgz(&[(path, b"x")]));
            assert!(
                error.ends_with("whose every part is a plain name"),
                "{error}"
            );
        }
        assert!(!folder.path().join("evil.js").exists());
        let loose = refused(tgz(&[(b"index.js", b"x")]));
        assert_eq!(
            loose,
            "`index.js` is not in a folder, as a module's .tgz holds its files, as npm packs them"
        );
    }

    #[test]
    fn a_module_has_a_most_files() {
        let folder = tempfile::tempdir().unwrap();
        let names: Vec<String> = (0..=Limit::ModuleFiles.max())
            .map(|n| format!("package/{n}.js"))
            .collect();
        let files: Vec<(&[u8], &[u8])> = names.iter().map(|n| (n.as_bytes(), &b""[..])).collect();
        let error = unpack(&tgz(&files), folder.path()).unwrap_err();
        assert_eq!(error, "it holds more than 1000 files and folders");
        unpack(&tgz(&files[1..]), folder.path()).unwrap();
    }

    #[test]
    fn a_module_unpacks_to_a_most_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let most = Limit::ModuleBytes.max();
        let zeros = vec![0; most];
        let error = unpack(&tgz(&[(b"package/big.js", &zeros)]), folder.path());
        assert_eq!(error, Err(format!("it unpacks to more than {most} bytes")));
    }

    proptest! {
        #[test]
        fn no_path_leads_out_of_the_module(raw in proptest::collection::vec(any::<u8>(), 0..64)) {
            if let Ok(Some(path)) = entry_path(&raw) {
                prop_assert!(path.components().all(|c| matches!(c, Component::Normal(_))));
                prop_assert!(Path::new("root").join(&path).starts_with("root"));
            }
        }

        #[test]
        fn plain_paths_are_kept(parts in proptest::collection::vec("m[a-z0-9_-]{0,7}(\\.[a-z]{1,3})?", 1..5)) {
            let raw = format!("package/{}", parts.join("/"));
            let path = entry_path(raw.as_bytes()).unwrap().unwrap();
            prop_assert_eq!(path, parts.iter().collect::<PathBuf>());
        }
    }
}
