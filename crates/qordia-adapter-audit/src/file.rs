//! The audit file: the lines of each run, in files of its own in the audit folder.

use core::time::Duration;
use std::fs::{self, DirEntry, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use qordia_audit::{AuditSink, Sealed};
use qordia_core::{Limit, Timestamp, lock};

/// What the name of every audit file ends with.
const EXTENSION: &str = ".ndjson";

/// Writes the lines of a run to files of its own in the audit folder, each named
/// `<start>-<pid>-<seq>.ndjson` by the run and the `seq` of its first line, as
/// `qordia audit verify` reads them. Each line is written as it comes, so a runtime that is
/// killed loses none. A file grows to [`Limit::AuditFileBytes`], and the folder to
/// [`Limit::AuditFolderBytes`] in at most [`Limit::AuditFiles`]: past them, the oldest files go,
/// but never one that a runtime writes.
pub struct AuditFile {
    folder: PathBuf,
    /// `<start>-<pid>`.
    run: String,
    writing: Mutex<Writing>,
}

enum Writing {
    /// No file yet: the next line starts one.
    Next,
    /// The file being written, and its size.
    Open(File, u64),
    /// A write failed. Lines after a gap would read as tampering, so the run writes no more, and
    /// the copy in a SIEM is the whole one.
    Stopped,
}

impl AuditFile {
    /// The audit file of the run that started at `start` as process `pid`, in `folder`.
    #[must_use]
    pub fn new(folder: PathBuf, start: Timestamp, pid: u32) -> Self {
        // `2026-12-10T14:30:05.123Z` as `20261210T143005123Z`: of one width, so runs sort by start.
        let start: String = start
            .to_iso8601()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        Self {
            folder,
            run: format!("{start}-{pid}"),
            writing: Mutex::new(Writing::Next),
        }
    }

    /// Starts the file of the run's lines from `seq` on, once the oldest files have made room.
    fn start(&self, seq: u64) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        prune(&self.folder);
        let mut options = OpenOptions::new();
        options.append(true).create_new(true);
        // Others may read it, but no runtime may remove it while it is written.
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(
            &mut options,
            winsafe::co::FILE_SHARE::READ.raw(),
        );
        let name = format!("{}-{seq}{EXTENSION}", self.run);
        let file = options.open(self.folder.join(name))?;
        // Elsewhere an open file can be removed, so a runtime that prunes tries its lock first.
        #[cfg(not(windows))]
        file.try_lock()?;
        Ok(file)
    }
}

impl AuditSink for AuditFile {
    fn send(&self, sealed: &Sealed) {
        let line = [sealed.line.as_bytes(), b"\n"].concat();
        let size = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let mut writing = lock(&self.writing);
        let (mut file, written) = match core::mem::replace(&mut *writing, Writing::Stopped) {
            Writing::Stopped => return,
            Writing::Open(file, written)
                if written.saturating_add(size) <= bytes(Limit::AuditFileBytes) =>
            {
                (file, written)
            }
            Writing::Open(..) | Writing::Next => {
                match self.start(sealed.record.seq.unwrap_or_default()) {
                    Ok(file) => (file, 0),
                    Err(error) => return stopped(&error, &self.folder),
                }
            }
        };
        match file.write_all(&line) {
            Ok(()) => *writing = Writing::Open(file, written.saturating_add(size)),
            Err(error) => stopped(&error, &self.folder),
        }
    }

    // Each line is written as it comes.
    fn flush(&self, _: Duration) {}
}

fn stopped(error: &io::Error, folder: &Path) {
    let folder = folder.display();
    tracing::error!(%error, %folder, "cannot write the audit file, so this run writes no more to it");
}

/// Removes the oldest audit files in `folder` until the rest leave room for a new one, within
/// [`Limit::AuditFolderBytes`] and [`Limit::AuditFiles`]. Runs go oldest first, and the files of
/// each lowest `seq` first, so what is left of a run is whole to its end. A file that cannot be
/// removed, as a runtime writes it, keeps the rest of its run.
fn prune(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let most = Limit::AuditFiles.max();
    let mut parts: Vec<Part> = entries
        .take(most.saturating_mul(2))
        .filter_map(|entry| Part::of(&entry.ok()?))
        .collect();
    parts.sort_unstable_by(|a, b| (&a.run, a.seq).cmp(&(&b.run, b.seq)));
    let room = bytes(Limit::AuditFolderBytes).saturating_sub(bytes(Limit::AuditFileBytes));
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

/// Removes the audit file at `path`, unless a runtime writes it.
fn remove(path: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    File::open(path)?.try_lock()?;
    fs::remove_file(path)
}

/// An audit file in the folder.
struct Part {
    /// `<start>-<pid>`.
    run: String,
    /// The `seq` of its first line.
    seq: u64,
    size: u64,
    path: PathBuf,
}

impl Part {
    /// The audit file `entry` is, if it is one.
    fn of(entry: &DirEntry) -> Option<Self> {
        let name = entry.file_name().into_string().ok()?;
        let (run, seq) = name.strip_suffix(EXTENSION)?.rsplit_once('-')?;
        Some(Self {
            run: run.to_owned(),
            seq: seq.parse().ok()?,
            size: entry.metadata().ok()?.len(),
            path: entry.path(),
        })
    }
}

/// A limit on a size, in bytes.
fn bytes(limit: Limit) -> u64 {
    u64::try_from(limit.max()).unwrap_or(u64::MAX)
}
