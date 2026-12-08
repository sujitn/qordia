//! On a desk started with `--dev`, notices when a module on this computer changes on disk, so its
//! window can load it again.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use qordia_core::lock;
use qordia_modules::{Loaded, MANIFEST_FILE, ModuleId};
use url::Url;

/// A file as it is: when it was last written and made, and its length. `None` while it cannot be
/// read or is empty, as while a build writes it. Its making time tells a file installed again
/// from the one before, as npm gives every file it installs the same time of writing.
type Stamp = Option<(SystemTime, Option<SystemTime>, u64)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamps {
    main: Stamp,
    manifest: Stamp,
}

impl Stamps {
    fn of(main: &Path, manifest: &Path) -> Self {
        Self {
            main: stamp(main),
            manifest: stamp(manifest),
        }
    }
}

/// A module's script and manifest, with what they were when it last loaded and at the last check.
#[derive(Debug)]
struct Watched {
    module: ModuleId,
    main: PathBuf,
    manifest: PathBuf,
    loaded: Stamps,
    last: Stamps,
}

impl Watched {
    /// Takes in the module's files as they are `now`: which of them differ from when it last
    /// loaded, and have not changed since the last check, so a build has finished writing them.
    /// A file that cannot be read is no change.
    fn next(&mut self, now: Stamps) -> Option<Changed> {
        let steady = now == self.last;
        self.last = now;
        let main = steady && now.main.is_some() && now.main != self.loaded.main;
        let manifest = steady && now.manifest.is_some() && now.manifest != self.loaded.manifest;
        if main {
            self.loaded.main = now.main;
        }
        if manifest {
            self.loaded.manifest = now.manifest;
        }
        let module = self.module.clone();
        (main || manifest).then_some(Changed {
            module,
            main,
            manifest,
        })
    }
}

/// A module whose files changed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    pub(crate) module: ModuleId,
    /// Whether its script changed, which its window loads again.
    pub(crate) main: bool,
    /// Whether its manifest changed, which applies only once the desk starts again.
    pub(crate) manifest: bool,
}

/// The modules on this computer, and their files. Its lock is a leaf: nothing else is taken while
/// it is held.
#[derive(Debug)]
pub(crate) struct Reloading(Mutex<Vec<Watched>>);

impl Reloading {
    /// Watches each of `modules` whose folder is on this computer.
    pub(crate) fn new(modules: &[Loaded]) -> Self {
        let watched = modules.iter().filter_map(|loaded| {
            let module = &loaded.module;
            let main = path_of(&module.main)?;
            let manifest = path_of(&module.folder.join(MANIFEST_FILE).ok()?)?;
            let loaded = Stamps::of(&main, &manifest);
            Some(Watched {
                module: module.id.clone(),
                main,
                manifest,
                loaded,
                last: loaded,
            })
        });
        Self(Mutex::new(watched.collect()))
    }

    /// The modules whose files have changed since the last call, as [`Watched::next`] tells.
    pub(crate) fn changed(&self) -> Vec<Changed> {
        let mut watched = lock(&self.0);
        let changed = watched.iter_mut().filter_map(|each| {
            let now = Stamps::of(&each.main, &each.manifest);
            each.next(now)
        });
        changed.collect()
    }
}

fn stamp(file: &Path) -> Stamp {
    let metadata = fs::metadata(file).ok()?;
    let len = metadata.len();
    (len > 0).then_some((metadata.modified().ok()?, metadata.created().ok(), len))
}

/// The file `url` names on this computer. WebAssembly has no files.
#[cfg(not(target_arch = "wasm32"))]
fn path_of(url: &Url) -> Option<PathBuf> {
    url.to_file_path().ok()
}

#[cfg(target_arch = "wasm32")]
fn path_of(_: &Url) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use proptest::prelude::*;
    use qordia_modules::Registry;
    use qordia_modules::fakes::listed;
    use semver::Version;

    use super::*;

    const CLOCK: &str = r#"{"id": "acme.clock", "version": "1.0.0", "engine": "*",
        "title": "Clock", "main": "index.js"}"#;

    /// The desk's modules: the one whose manifest is at `at`.
    fn registry(at: &Url) -> Registry {
        let module = qordia_modules::parse(CLOCK.as_bytes(), at).unwrap();
        Registry::build(vec![listed(module)], &[], &Version::new(0, 1, 0)).0
    }

    fn write(folder: &Path, file: &str, text: &str) {
        fs::write(folder.join(file), text).unwrap();
    }

    fn change(main: bool, manifest: bool) -> Vec<Changed> {
        let module = ModuleId::parse("acme.clock").unwrap();
        vec![Changed {
            module,
            main,
            manifest,
        }]
    }

    /// A file written at second `at`, or none.
    fn file(at: Option<u64>) -> Stamp {
        at.map(|at| (UNIX_EPOCH + Duration::from_secs(at), None, 1))
    }

    fn files() -> impl Strategy<Value = Stamps> {
        let one = || proptest::option::of(0..3_u64).prop_map(file);
        (one(), one()).prop_map(|(main, manifest)| Stamps { main, manifest })
    }

    proptest! {
        #[test]
        fn a_file_counts_once_for_each_readable_change_that_held_for_a_check(
            first in files(),
            then in proptest::collection::vec(files(), 0..40),
        ) {
            let module = ModuleId::parse("acme.clock").unwrap();
            let (main, manifest) = (PathBuf::new(), PathBuf::new());
            let mut watched = Watched { module, main, manifest, loaded: first, last: first };
            let (mut last, mut mains, mut manifests) = (first, vec![first.main], vec![first.manifest]);
            // At the end the files stay as they are, so the last change counts.
            let settled: Vec<Stamps> = then.last().map(|now| vec![*now; 2]).unwrap_or_default();
            for now in then.iter().chain(&settled).copied() {
                let changed = watched.next(now);
                let (main, manifest) = changed.map_or((false, false), |c| (c.main, c.manifest));
                prop_assert!(!(main || manifest) || now == last, "only once it has held");
                if main {
                    prop_assert!(now.main.is_some());
                    prop_assert_ne!(mains.last(), Some(&now.main), "a change counts once");
                    mains.push(now.main);
                }
                if manifest {
                    prop_assert!(now.manifest.is_some());
                    prop_assert_ne!(manifests.last(), Some(&now.manifest));
                    manifests.push(now.manifest);
                }
                last = now;
            }
            if let Some(now) = then.last() {
                prop_assert!(now.main.is_none() || mains.last() == Some(&now.main));
                prop_assert!(now.manifest.is_none() || manifests.last() == Some(&now.manifest));
            }
        }
    }

    #[test]
    fn the_files_of_a_module_are_watched_until_they_have_changed_and_held() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        write(folder, "qordia-module.json", CLOCK);
        write(folder, "index.js", "1");
        let at = Url::from_file_path(folder.join("qordia-module.json")).unwrap();
        let reloading = Reloading::new(registry(&at).modules());
        assert_eq!(reloading.changed(), []);
        write(folder, "index.js", "22");
        assert_eq!(reloading.changed(), []);
        assert_eq!(reloading.changed(), change(true, false));
        assert_eq!(reloading.changed(), []);

        // Deleted or emptied, as a build may do first, is no change.
        fs::remove_file(folder.join("index.js")).unwrap();
        assert_eq!((reloading.changed(), reloading.changed()), (vec![], vec![]));
        write(folder, "index.js", "");
        assert_eq!((reloading.changed(), reloading.changed()), (vec![], vec![]));
        write(folder, "index.js", "333");
        assert_eq!(
            (reloading.changed(), reloading.changed()),
            (vec![], change(true, false))
        );

        // A manifest that names another script counts while the old one has gone.
        write(folder, "qordia-module.json", "{}");
        fs::remove_file(folder.join("index.js")).unwrap();
        assert_eq!(
            (reloading.changed(), reloading.changed()),
            (vec![], change(false, true))
        );
    }

    #[test]
    fn a_module_from_the_network_is_not_watched() {
        let at = Url::parse("https://modules.example/clock/qordia-module.json").unwrap();
        assert_eq!(lock(&Reloading::new(registry(&at).modules()).0).len(), 0);
    }
}
