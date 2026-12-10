//! The audit file: the lines of each run, in files of its own in the audit folder.

use core::time::Duration;
use std::path::PathBuf;

use qordia_audit::{AuditSink, Sealed};
use qordia_core::{Limit, Timestamp};

use crate::rotating::{Kind, Rotating};

pub(crate) const AUDIT: Kind = Kind {
    extension: ".ndjson",
    file: Limit::AuditFileBytes,
    folder: Limit::AuditFolderBytes,
    files: Limit::AuditFiles,
};

/// Writes the lines of a run to files of its own in the audit folder, each named
/// `<start>-<pid>-<seq>.ndjson` by the run and the `seq` of its first line, as
/// `qordia audit verify` reads them. Each line is written as it comes, so a runtime that is
/// killed loses none. A file grows to [`Limit::AuditFileBytes`], and the folder to
/// [`Limit::AuditFolderBytes`] in at most [`Limit::AuditFiles`]: past them, the oldest files go,
/// but never one that a runtime writes. Once a write fails, the run writes no more, as lines after
/// a gap would read as tampering: the copy in a SIEM is the whole one.
pub struct AuditFile {
    file: Rotating,
}

impl AuditFile {
    /// The audit file of the run that started at `start` as process `pid`, in `folder`.
    #[must_use]
    pub fn new(folder: PathBuf, start: Timestamp, pid: u32) -> Self {
        Self {
            file: Rotating::new(folder, start, pid, &AUDIT),
        }
    }
}

impl AuditSink for AuditFile {
    fn send(&self, sealed: &Sealed) {
        let line = [sealed.line.as_bytes(), b"\n"].concat();
        if let Err(error) = self
            .file
            .write(&line, sealed.record.seq.unwrap_or_default())
        {
            let folder = self.file.folder().display();
            tracing::error!(%error, %folder, "cannot write the audit file, so this run writes no more to it");
        }
    }

    // Each line is written as it comes.
    fn flush(&self, _: Duration) {}
}
