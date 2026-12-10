//! The log file: what the runtime logs, in files of each run in the logs folder.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use qordia_core::{Limit, Timestamp};

use crate::rotating::{Kind, Rotating};

pub(crate) const LOG: Kind = Kind {
    extension: ".log",
    file: Limit::LogFileBytes,
    folder: Limit::LogFolderBytes,
    files: Limit::LogFiles,
};

/// Writes the log of a run to files of its own in the logs folder, each named
/// `<start>-<pid>-<line>.log` by the run and how many lines it wrote before. Each line is written
/// as it comes, and the first starts the first file, so a run that logs nothing leaves none. A
/// file grows to [`Limit::LogFileBytes`], and the folder to [`Limit::LogFolderBytes`] in at most
/// [`Limit::LogFiles`]: past them, the oldest files go. Once a write fails, the run writes no
/// more: the error says so, once.
#[derive(Clone)]
pub struct LogFile(Arc<Log>);

struct Log {
    file: Rotating,
    lines: AtomicU64,
}

impl LogFile {
    /// The log file of the run that started at `start` as process `pid`, in `folder`.
    #[must_use]
    pub fn new(folder: PathBuf, start: Timestamp, pid: u32) -> Self {
        Self(Arc::new(Log {
            file: Rotating::new(folder, start, pid, &LOG),
            lines: AtomicU64::new(0),
        }))
    }
}

impl Write for LogFile {
    /// `line` must be a whole one, as a log writes it.
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let before = self.0.lines.fetch_add(1, Ordering::Relaxed);
        self.0.file.write(line, before).map_err(|error| {
            let folder = self.0.file.folder().display();
            io::Error::other(format!(
                "cannot write the log in {folder}, so this run writes no more to it: {error}"
            ))
        })?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_run_logs_into_files_of_its_own_from_its_first_line() {
        let folder = tempfile::tempdir().unwrap();
        let logs = folder.path().join("logs");
        let mut log = LogFile::new(logs.clone(), Timestamp::from_millis(0), 7);
        assert!(!logs.exists(), "a run that logs nothing leaves no file");
        log.write_all(b"one\n").unwrap();
        log.clone().write_all(b"two\n").unwrap();
        let names: Vec<_> = fs::read_dir(&logs)
            .unwrap()
            .map(|it| it.unwrap().file_name())
            .collect();
        assert_eq!(names, ["19700101T000000000Z-7-0.log"]);
        let text = fs::read_to_string(logs.join("19700101T000000000Z-7-0.log")).unwrap();
        assert_eq!(text, "one\ntwo\n");
    }
}
