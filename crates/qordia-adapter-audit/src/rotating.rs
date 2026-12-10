//! Files a run writes line by line, in a folder of their own that keeps the newest within its
//! limits: the audit file's and the log's.

use std::fs::{self, DirEntry, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use qordia_core::{Limit, Timestamp, lock};

/// A kind of file: what its name ends with, and its limits.
pub(crate) struct Kind {
    /// What the name of each file ends with, such as `.log`.
    pub(crate) extension: &'static str,
    /// Largest file. Past it, the run's lines go on in a new one.
    pub(crate) file: Limit,
    /// Largest the folder grows. Past it, the oldest files go.
    pub(crate) folder: Limit,
    /// Most files the folder holds. Past them, the oldest go.
    pub(crate) files: Limit,
}

/// Writes the lines of a run to files of its own in `folder`, each named
/// `<start>-<pid>-<first><extension>` by the run and the number its caller gives its first line.
/// Each line is written as it comes, so a runtime that is killed loses none. A file grows to its
/// kind's cap, and the folder to its caps: past them, the oldest files go, but never one that a
/// runtime writes.
pub(crate) struct Rotating {
    folder: PathBuf,
    /// `<start>-<pid>`.
    run: String,
    kind: &'static Kind,
    writing: Mutex<Writing>,
}

enum Writing {
    /// No file yet: the next line starts one.
    Next,
    /// The file being written, and its size.
    Open(File, u64),
    /// A write failed, and the run writes no more.
    Stopped,
}

impl Rotating {
    /// The files of `kind` of the run that started at `start` as process `pid`, in `folder`.
    pub(crate) fn new(folder: PathBuf, start: Timestamp, pid: u32, kind: &'static Kind) -> Self {
        Self {
            folder,
            // Of one width, so runs sort by start.
            run: format!("{}-{pid}", start.to_compact()),
            kind,
            writing: Mutex::new(Writing::Next),
        }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Writes `line`, whole, in a file named by `first` if it starts one.
    ///
    /// # Errors
    ///
    /// When a write fails: then the run writes no more, and later lines are dropped without one,
    /// so a disk that stays full costs no line a scan of the folder. It logs nothing, as the log is
    /// written here too.
    pub(crate) fn write(&self, line: &[u8], first: u64) -> io::Result<()> {
        let size = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let mut writing = lock(&self.writing);
        let (mut file, written) = match core::mem::replace(&mut *writing, Writing::Stopped) {
            Writing::Stopped => return Ok(()),
            Writing::Open(file, written)
                if written.saturating_add(size) <= bytes(self.kind.file) =>
            {
                (file, written)
            }
            Writing::Open(..) | Writing::Next => (self.start(first)?, 0),
        };
        file.write_all(line)?;
        *writing = Writing::Open(file, written.saturating_add(size));
        Ok(())
    }

    /// Starts the file of the run's lines from `first` on, once the oldest files have made room.
    fn start(&self, first: u64) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        prune(&self.folder, self.kind);
        let mut options = OpenOptions::new();
        options.append(true).create_new(true);
        // Others may read it, but no runtime may remove it while it is written.
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(
            &mut options,
            winsafe::co::FILE_SHARE::READ.raw(),
        );
        let name = format!("{}-{first}{}", self.run, self.kind.extension);
        let file = options.open(self.folder.join(name))?;
        // Elsewhere an open file can be removed, so a runtime that prunes tries its lock first.
        #[cfg(not(windows))]
        file.try_lock()?;
        Ok(file)
    }
}

/// Removes the oldest files of `kind` in `folder` until the rest leave room for a new one, within
/// its limits. Runs go oldest first, and the files of each lowest `first` first, so what is
/// left of a run is whole to its end. A file that cannot be removed, as a runtime writes it,
/// keeps the rest of its run.
fn prune(folder: &Path, kind: &Kind) {
    let Ok(mut parts) = parts(folder, kind) else {
        return;
    };
    let most = kind.files.max();
    parts.sort_unstable_by(|a, b| (&a.run, a.first).cmp(&(&b.run, b.first)));
    let room = bytes(kind.folder).saturating_sub(bytes(kind.file));
    let mut size = parts
        .iter()
        .fold(0, |sum: u64, part| sum.saturating_add(part.size));
    let mut count = parts.len();
    let mut kept: Option<&str> = None;
    for part in &parts {
        if size <= room && count < most {
            break;
        }
        if kept == Some(&part.run) {
            continue;
        }
        if remove(&part.path).is_ok() {
            size = size.saturating_sub(part.size);
            count = count.saturating_sub(1);
        } else {
            kept = Some(&part.run);
        }
    }
}

/// The newest files of `kind` in `folder`, within `budget` bytes in all: the latest runs first,
/// and the last files of each, so that what is taken of a run is whole to its end, as
/// `qordia audit verify` wants. Nothing if there is no folder.
///
/// # Errors
///
/// When the folder cannot be read.
pub(crate) fn newest(folder: &Path, kind: &Kind, budget: Limit) -> io::Result<Vec<PathBuf>> {
    let mut parts = match parts(folder, kind) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        parts => parts?,
    };
    parts.sort_unstable_by(|a, b| (&b.run, b.first).cmp(&(&a.run, a.first)));
    let mut size = 0_u64;
    let within = parts.into_iter().take_while(|part| {
        size = size.saturating_add(part.size);
        size <= bytes(budget)
    });
    Ok(within.map(|part| part.path).collect())
}

/// The files of `kind` in `folder`, as many as its limit allows twice over.
fn parts(folder: &Path, kind: &Kind) -> io::Result<Vec<Part>> {
    let entries = fs::read_dir(folder)?.take(kind.files.max().saturating_mul(2));
    let parts = entries.filter_map(|entry| Part::of(&entry.ok()?, kind.extension));
    Ok(parts.collect())
}

/// Removes the file at `path`, unless a runtime writes it.
fn remove(path: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    File::open(path)?.try_lock()?;
    fs::remove_file(path)
}

/// A file of a run in the folder.
struct Part {
    /// `<start>-<pid>`.
    run: String,
    /// The number of its first line.
    first: u64,
    size: u64,
    path: PathBuf,
}

impl Part {
    /// The file `entry` is, if it is one with `extension`.
    fn of(entry: &DirEntry, extension: &str) -> Option<Self> {
        let name = entry.file_name().into_string().ok()?;
        let (run, first) = name.strip_suffix(extension)?.rsplit_once('-')?;
        let path = entry.path();
        // From the file, not the listing: on Windows, the listing may give the size a file that
        // another runtime still writes had some time ago.
        let size = fs::symlink_metadata(&path).ok()?.len();
        Some(Self {
            run: run.to_owned(),
            first: first.parse().ok()?,
            size,
            path,
        })
    }
}

/// A limit on a size, in bytes.
fn bytes(limit: Limit) -> u64 {
    u64::try_from(limit.max()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::log::LOG;

    fn names(files: &[PathBuf]) -> Vec<String> {
        let names = files
            .iter()
            .map(|file| file.file_name().unwrap().to_string_lossy());
        names.map(String::from).collect()
    }

    #[test]
    fn the_newest_are_the_last_files_of_the_latest_runs_within_the_budget() {
        let folder = tempfile::tempdir().unwrap();
        let budget = bytes(Limit::DiagnosticsBytes);
        let write = |name: &str, size| {
            let file = File::create(folder.path().join(name)).unwrap();
            file.set_len(size).unwrap();
        };
        write("20261209T000000000Z-1-0.log", 1);
        for first in [0, 9, 10] {
            write(&format!("20261210T000000000Z-2-{first}.log"), budget / 4);
        }
        write("20261211T000000000Z-3-0.log", budget / 4);
        write("20261211T000000000Z-3-0.ndjson", 1);
        let taken = |folder: &Path| names(&newest(folder, &LOG, Limit::DiagnosticsBytes).unwrap());
        let latest = [
            "20261211T000000000Z-3-0.log",
            "20261210T000000000Z-2-10.log",
            "20261210T000000000Z-2-9.log",
            "20261210T000000000Z-2-0.log",
        ];
        assert_eq!(taken(folder.path()), latest, "the budget to the byte");
        write("20261211T000000000Z-3-0.log", budget / 4 + 1);
        assert_eq!(
            taken(folder.path()),
            latest[..3],
            "a byte more leaves out the oldest, and nothing after it"
        );
        assert_eq!(taken(&folder.path().join("missing")), Vec::<String>::new());
    }
}
