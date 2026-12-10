//! The runtime's crash dumps, in its `crashes` folder: its own, which a process of its own writes
//! as it crashes, and its webviews', moved from where WebView2 writes them. The folder keeps the
//! newest `Limit::CrashDumps`, sent or not, within `Limit::CrashFolderBytes`. Two desks that
//! start at once may both send the same dump.

use core::cmp::Reverse;
use core::time::Duration;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use minidumper_child::{ClientHandle, MinidumperChild};
use qordia_audit::{Crashed, Minidump};
use qordia_core::{Limit, Timestamp};

/// The extension of a dump, and the one added once it is sent or refused for good.
const DUMP: &str = "dmp";
const SENT: &str = "sent";

/// Tell the process that watches the runtime what it is, and where it keeps a dump.
const WATCHER: &str = "QORDIA_CRASH_WATCHER";
const FOLDER: &str = "QORDIA_CRASH_FOLDER";

/// How long the runtime waits for the process that watches it.
const CONNECT: Duration = Duration::from_secs(1);

/// The process that watches the runtime, as a thread starts it. While this lives, a crash of the
/// runtime leaves a dump.
pub struct CrashWatch {
    _starting: JoinHandle<Option<ClientHandle>>,
}

/// Has a process of its own watch this one, and keep a minidump in `folder` if this one crashes.
/// That process is this binary run again, which [`run_crash_watcher`] runs. A thread starts it,
/// as that takes some 50 ms, in which a crash leaves no dump. `None`, logged, if the thread
/// cannot start.
#[must_use]
pub fn watch_for_crashes(folder: &Path) -> Option<CrashWatch> {
    let told = folder.to_path_buf();
    let watcher = watcher(folder).on_process(move |process| {
        process.env(FOLDER, told);
    });
    let starting = thread::Builder::new().name("qordia-crash-watch".to_owned());
    let starting = starting.spawn(|| {
        let watching = watcher.spawn();
        let watching = watching
            .inspect_err(|error| tracing::warn!(%error, "a crash of the runtime leaves no dump"))
            .ok()?;
        #[cfg(all(windows, debug_assertions))]
        crash_when_asked();
        Some(watching)
    });
    let starting = starting
        .inspect_err(|error| tracing::warn!(%error, "a crash of the runtime leaves no dump"))
        .ok()?;
    Some(CrashWatch {
        _starting: starting,
    })
}

/// In the process [`watch_for_crashes`] starts, watches the runtime, and ends as it ends. Called
/// first, before the runtime does anything. Elsewhere, it returns at once.
pub fn run_crash_watcher() {
    let Some(folder) = std::env::var_os(FOLDER) else {
        return;
    };
    let watcher = watcher(Path::new(&folder));
    if watcher.is_crash_reporter_process() {
        // It ends this process as the runtime ends, and returns only if it cannot watch.
        drop(watcher.spawn());
        std::process::exit(1);
    }
}

/// What watches the runtime, and keeps a dump in `folder`.
fn watcher(folder: &Path) -> MinidumperChild {
    let kept = folder.to_path_buf();
    MinidumperChild::new()
        .with_crashes_dir(folder.join("writing"))
        .with_server_env_var(WATCHER.to_owned())
        .with_client_connect_timeout(CONNECT)
        .on_minidump(move |_, written| keep(&kept, written))
}

/// The `crashes` folder of the runtime.
#[derive(Clone)]
pub struct Crashes {
    folder: PathBuf,
}

/// A dump in the folder.
struct Kept {
    written: SystemTime,
    size: u64,
    sent: bool,
    dump: Minidump,
}

impl Crashes {
    /// The folder `folder`, made when first needed.
    #[must_use]
    pub const fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Moves in the dumps WebView2 wrote in `reports`, keeps the newest the limits allow, and
    /// gives those not yet sent, oldest first.
    #[must_use]
    pub fn gather(&self, reports: Option<&Path>) -> Vec<Minidump> {
        if let Err(error) = fs::create_dir_all(&self.folder) {
            tracing::error!(%error, "cannot make the folder of crash dumps");
            return Vec::new();
        }
        if let Some(reports) = reports {
            self.gather_webview(reports);
        }
        let mut kept = self.kept();
        kept.sort_by_key(|dump| Reverse(dump.written));
        let (room, mut size) = (Limit::CrashFolderBytes.max(), 0_u64);
        let within = kept.iter().take_while(|dump| {
            size = size.saturating_add(dump.size);
            usize::try_from(size).is_ok_and(|size| size <= room)
        });
        let within = within.count().min(Limit::CrashDumps.max());
        for old in kept.drain(within..) {
            if let Err(error) = fs::remove_file(&old.dump.file) {
                tracing::warn!(%error, "cannot remove an old crash dump");
            }
        }
        let unsent = kept.into_iter().rev().filter(|dump| !dump.sent);
        unsent.map(|kept| kept.dump).collect()
    }

    /// Moves each dump in `reports` into the folder. One WebView2 is still writing stays there,
    /// for the next start.
    fn gather_webview(&self, reports: &Path) {
        let dumps = files(reports).into_iter().filter(|(file, _)| is_dump(file));
        let named =
            dumps.filter_map(|(file, _)| Some((file.file_name()?.to_str()?.to_owned(), file)));
        for (name, file) in named {
            let to = self
                .folder
                .join(format!("{}-{name}", Crashed::Webview.name()));
            if let Err(error) = fs::rename(&file, to) {
                tracing::warn!(%error, "a webview's crash dump waits for the next start");
            }
        }
    }

    /// A line for each dump in the folder, newest first, then for each WebView2 keeps in
    /// `reports` until a desk next starts: what crashed, when, how large its dump is, and whether
    /// it was sent. Nothing is moved, and no dump is read.
    pub(crate) fn listed(&self, reports: Option<&Path>) -> Vec<String> {
        let waiting = reports.map(files).unwrap_or_default().into_iter();
        let waiting = waiting.filter(|(file, _)| is_dump(file));
        let mut dumps = self.kept();
        dumps.extend(waiting.filter_map(|(file, metadata)| {
            Some(Kept {
                written: metadata.modified().ok()?,
                size: metadata.len(),
                sent: false,
                dump: Minidump {
                    file,
                    of: Crashed::Webview,
                },
            })
        }));
        dumps.sort_by_key(|dump| Reverse(dump.written));
        let line = |dump: Kept| {
            let since = dump.written.duration_since(UNIX_EPOCH).unwrap_or_default();
            let when = Timestamp::EPOCH.saturating_add(since).to_iso8601();
            let sent = if dump.sent { "sent" } else { "not sent" };
            format!("{} {when} {} bytes, {sent}", dump.dump.of.name(), dump.size)
        };
        dumps.into_iter().map(line).collect()
    }

    /// The dumps in the folder, sent or not.
    fn kept(&self) -> Vec<Kept> {
        let dumps = files(&self.folder)
            .into_iter()
            .filter_map(|(file, metadata)| {
                let (of, _) = file.file_name()?.to_str()?.split_once('-')?;
                let of = Crashed::ALL.into_iter().find(|it| it.name() == of)?;
                let sent = file.extension().is_some_and(|it| it == SENT);
                (sent || is_dump(&file)).then_some(Kept {
                    written: metadata.modified().ok()?,
                    size: metadata.len(),
                    sent,
                    dump: Minidump { file, of },
                })
            });
        dumps.collect()
    }
}

/// Marks `dump` sent, or refused for good, so that it is not sent again.
pub fn sent(dump: &Minidump) {
    let to = dump.file.with_extension(format!("{DUMP}.{SENT}"));
    if let Err(error) = fs::rename(&dump.file, to) {
        tracing::warn!(%error, "cannot mark a crash dump sent");
    }
}

/// Keeps the runtime's dump `written`, whole, in `folder`. Moved, it is not there for the
/// process that wrote it to remove, which that process lets be.
fn keep(folder: &Path, written: &Path) {
    let Some(name) = written.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let file = folder.join(format!("{}-{name}", Crashed::Runtime.name()));
    if let Err(error) = fs::rename(written, file) {
        tracing::error!(%error, "cannot keep a crash dump");
    }
}

/// The files in `folder`, as many as twice the dumps it may keep.
fn files(folder: &Path) -> Vec<(PathBuf, Metadata)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let listed = entries.take(Limit::CrashDumps.max().saturating_mul(2));
    let files = listed.filter_map(|entry| {
        let entry = entry.ok()?;
        let metadata = entry.metadata().ok()?;
        metadata.is_file().then(|| (entry.path(), metadata))
    });
    files.collect()
}

fn is_dump(file: &Path) -> bool {
    file.extension().is_some_and(|it| it == DUMP)
}

/// Crashes the runtime once there is a file where `QORDIA_TEST_CRASH` says, for
/// `pnpm test:crashes`, looking every 100 ms for 10 minutes. In a debug build only.
#[cfg(all(windows, debug_assertions))]
fn crash_when_asked() {
    let Some(file) = std::env::var_os("QORDIA_TEST_CRASH").map(PathBuf::from) else {
        return;
    };
    let crashing = thread::Builder::new().name("qordia-test-crash".to_owned());
    let crashing = crashing.spawn(move || {
        for _ in 0..6_000 {
            if file.exists() {
                qordia_sys_windows::crash();
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
    if let Err(error) = crashing {
        tracing::warn!(%error, "cannot crash for a test");
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::UNIX_EPOCH;

    use super::*;

    /// A dump named `name` in `folder`, of `size` bytes, written `minutes` after a fixed time.
    fn dump(folder: &Path, name: &str, size: u64, minutes: u64) -> PathBuf {
        let file = folder.join(name);
        let written = UNIX_EPOCH + Duration::from_secs(1_765_000_000 + minutes * 60);
        let dump = File::create(&file).unwrap();
        dump.set_len(size).unwrap();
        dump.set_modified(written).unwrap();
        file
    }

    fn names(dumps: &[Minidump]) -> Vec<String> {
        let names = dumps
            .iter()
            .map(|dump| dump.file.file_name().unwrap().to_string_lossy());
        names.map(String::from).collect()
    }

    #[test]
    fn webview_dumps_are_moved_in_and_not_sent_again_once_sent() {
        let (reports, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let crashes = Crashes::new(folder.path().join("crashes"));
        dump(reports.path(), "a.dmp", 4, 1);
        dump(reports.path(), "settings.dat", 4, 2);
        let gathered = crashes.gather(Some(reports.path()));
        assert_eq!(names(&gathered), ["webview-a.dmp"]);
        assert_eq!(gathered[0].of, Crashed::Webview);
        assert!(!reports.path().join("a.dmp").exists(), "moved, not copied");
        assert!(reports.path().join("settings.dat").exists());

        sent(&gathered[0]);
        dump(reports.path(), "b.dmp", 4, 3);
        let again = crashes.gather(Some(reports.path()));
        assert_eq!(names(&again), ["webview-b.dmp"], "a, sent, is not again");
        assert!(folder.path().join("crashes/webview-a.dmp.sent").exists());
    }

    #[test]
    fn the_folder_keeps_the_newest_dumps_and_gives_those_unsent_oldest_first() {
        let folder = tempfile::tempdir().unwrap();
        let crashes = Crashes::new(folder.path().to_path_buf());
        let kept = Limit::CrashDumps.max();
        for minute in 0..=u64::try_from(kept).unwrap() {
            dump(
                folder.path(),
                &format!("runtime-{minute:02}.dmp"),
                4,
                minute,
            );
        }
        let writing = folder.path().join("writing");
        fs::create_dir(&writing).unwrap();
        keep(folder.path(), &dump(&writing, "latest.dmp", 4, 40));
        dump(folder.path(), "runtime-other.tmp", 4, 41);
        let unsent = crashes.gather(None);
        assert_eq!(unsent.len(), kept);
        let names = names(&unsent);
        assert_eq!(names.first().map(String::as_str), Some("runtime-02.dmp"));
        assert_eq!(names.last().map(String::as_str), Some("runtime-latest.dmp"));
        assert!(
            !folder.path().join("runtime-00.dmp").exists(),
            "the oldest went"
        );
        assert!(!writing.join("latest.dmp").exists(), "moved, not copied");
    }

    #[test]
    fn a_listing_names_each_dump_and_moves_none() {
        let (reports, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let crashes = Crashes::new(folder.path().to_path_buf());
        dump(folder.path(), "runtime-a.dmp", 7, 1);
        dump(folder.path(), "webview-b.dmp.sent", 9, 2);
        dump(folder.path(), "notes.txt", 1, 3);
        dump(reports.path(), "c.dmp", 5, 4);
        dump(reports.path(), "settings.dat", 1, 5);
        let kept = [
            "webview 2025-12-06T05:48:40.000Z 9 bytes, sent",
            "runtime 2025-12-06T05:47:40.000Z 7 bytes, not sent",
        ];
        assert_eq!(crashes.listed(None), kept);
        let waiting = "webview 2025-12-06T05:50:40.000Z 5 bytes, not sent";
        assert_eq!(
            crashes.listed(Some(reports.path())),
            [&[waiting][..], &kept].concat()
        );
        assert!(folder.path().join("runtime-a.dmp").exists());
        assert!(reports.path().join("c.dmp").exists(), "listed, not moved");
    }

    #[test]
    fn the_folder_keeps_no_more_bytes_than_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        let crashes = Crashes::new(folder.path().to_path_buf());
        let room = u64::try_from(Limit::CrashFolderBytes.max()).unwrap();
        dump(folder.path(), "runtime-old.dmp", 4, 1);
        dump(folder.path(), "webview-large.dmp", room / 2 + 1, 2);
        dump(folder.path(), "webview-new.dmp", room / 2, 3);
        let kept = crashes.gather(None);
        assert_eq!(
            names(&kept),
            ["webview-new.dmp"],
            "past the limit, the oldest go"
        );
        assert!(!folder.path().join("runtime-old.dmp").exists());
    }
}
