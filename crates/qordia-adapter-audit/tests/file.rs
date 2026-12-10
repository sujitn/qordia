//! What the audit file writes, and what it removes to make room.
#![cfg(test)]

use std::fs::{self, File};
use std::path::Path;
use std::sync::Arc;

use qordia_adapter_audit::AuditFile;
use qordia_audit::fakes::{about, one_of_each, origin};
use qordia_audit::{AuditSink, Auditor, Sealed};
use qordia_core::fakes::FakeClock;
use qordia_core::{Limit, Timestamp};
use qordia_types::audit_event_v1::AuditRecord;

/// The run that `qordia-audit` and `qordia audit verify` are tested on.
const FIXTURE: &str = include_str!("../../qordia-audit/tests/fixtures/chain/run.ndjson");
const START: Timestamp = Timestamp::from_millis(1_765_359_000_123);
/// The run's name, as `START` and the process 1 make it.
const RUN: &str = "20251210T093000123Z-1";
/// An older run.
const OLD: &str = "20240101T000000000Z-7";

fn sealed(line: &str) -> Sealed {
    Sealed {
        line: line.to_owned(),
        record: serde_json::from_str(line).unwrap(),
    }
}

/// A line of `len` bytes as the record `seq`: the file writes the line and reads only the `seq`.
fn filler(seq: u64, len: usize) -> Sealed {
    let line = FIXTURE.lines().next().unwrap();
    let mut record: AuditRecord = serde_json::from_str(line).unwrap();
    record.seq = Some(seq);
    Sealed {
        line: "x".repeat(len),
        record,
    }
}

/// The names in `folder`, sorted.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Files of `run` in `folder`, `seq` and size, as other runs left them.
fn left(folder: &Path, run: &str, files: &[(u64, u64)]) {
    for (seq, size) in files {
        let file = File::create(folder.join(format!("{run}-{seq}.ndjson"))).unwrap();
        file.set_len(*size).unwrap();
    }
}

/// The names in `folder` once a run starts there, beside the `files` of an older run.
fn started_beside(folder: &Path, files: &[(u64, u64)]) -> Vec<String> {
    left(folder, OLD, files);
    let file = AuditFile::new(folder.to_owned(), START, 1);
    file.send(&filler(0, 10));
    names(folder)
}

fn file_bytes() -> u64 {
    u64::try_from(Limit::AuditFileBytes.max()).unwrap()
}

#[test]
fn writes_each_line_as_it_comes_in_a_file_named_by_its_run_and_first_seq() {
    let folder = tempfile::tempdir().unwrap();
    let file = AuditFile::new(folder.path().to_owned(), START, 1);
    for line in FIXTURE.lines() {
        file.send(&sealed(line));
    }
    let name = format!("{RUN}-0.ndjson");
    assert_eq!(names(folder.path()), [name.as_str()]);
    let written = fs::read_to_string(folder.path().join(name)).unwrap();
    assert_eq!(written, FIXTURE, "byte for byte");
}

#[test]
fn every_type_of_record_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let file = Arc::new(AuditFile::new(folder.path().to_owned(), START, 1));
    let auditor = Auditor::new(origin(), Arc::new(FakeClock::new(START)), vec![file]);
    auditor.begin();
    let about = about().unwrap();
    let events = one_of_each(&about);
    for event in &events {
        auditor.record(event);
    }
    let written = fs::read_to_string(folder.path().join(format!("{RUN}-0.ndjson"))).unwrap();
    let types = written.lines().map(|line| sealed(line).record.type_);
    let kinds = events.iter().map(qordia_audit::Event::kind);
    assert!(types.eq(kinds), "one line for each event, in order");
}

#[test]
fn a_full_file_is_followed_by_one_named_by_its_first_seq() {
    let folder = tempfile::tempdir().unwrap();
    let file = AuditFile::new(folder.path().to_owned(), START, 1);
    // A line and its line break are 1 KiB.
    let per_file = file_bytes() / 1024;
    for seq in 0..=per_file {
        file.send(&filler(seq, 1023));
    }
    let made = [
        format!("{RUN}-0.ndjson"),
        format!("{RUN}-{per_file}.ndjson"),
    ];
    assert_eq!(names(folder.path()), made);
    let size = |name: &str| fs::metadata(folder.path().join(name)).unwrap().len();
    assert_eq!((size(&made[0]), size(&made[1])), (file_bytes(), 1024));
}

#[test]
fn the_oldest_files_go_first_each_run_from_its_lowest_seq() {
    let folder = tempfile::tempdir().unwrap();
    // 72 MiB, of `seq`s whose names do not sort as their numbers.
    let seqs = [
        0, 9000, 10_000, 20_000, 100_000, 200_000, 300_000, 400_000, 500_000,
    ];
    let files: Vec<(u64, u64)> = seqs.iter().map(|seq| (*seq, file_bytes())).collect();
    let names = started_beside(folder.path(), &files);
    let kept = |seq: u64| names.contains(&format!("{OLD}-{seq}.ndjson"));
    assert!(!kept(0) && !kept(9000), "{names:?}");
    assert!(kept(10_000) && kept(500_000), "{names:?}");
    assert!(names.contains(&format!("{RUN}-0.ndjson")));
}

#[test]
fn the_folder_holds_at_most_so_many_files() {
    let folder = tempfile::tempdir().unwrap();
    let most = u64::try_from(Limit::AuditFiles.max()).unwrap();
    let files: Vec<(u64, u64)> = (0..most).map(|seq| (seq, 1)).collect();
    let names = started_beside(folder.path(), &files);
    assert_eq!(names.len(), Limit::AuditFiles.max());
    assert!(!names.contains(&format!("{OLD}-0.ndjson")));
    assert!(names.contains(&format!("{OLD}-1.ndjson")));
}

#[test]
fn a_file_another_runtime_writes_is_left_with_the_rest_of_its_run() {
    let folder = tempfile::tempdir().unwrap();
    let other = AuditFile::new(folder.path().to_owned(), Timestamp::from_millis(0), 7);
    other.send(&filler(0, 10));
    let newer = "20240101T000000000Z-8";
    let files: Vec<(u64, u64)> = (0..8).map(|seq| (seq, file_bytes())).collect();
    left(folder.path(), newer, &files);
    let file = AuditFile::new(folder.path().to_owned(), START, 1);
    file.send(&filler(0, 10));
    other.send(&filler(1, 10));
    let names = names(folder.path());
    let written = folder.path().join("19700101T000000000Z-7-0.ndjson");
    let lines = fs::read_to_string(written).unwrap();
    assert_eq!(lines, format!("{0}\n{0}\n", "x".repeat(10)), "it goes on");
    let kept = |seq: u64| names.contains(&format!("{newer}-{seq}.ndjson"));
    assert!(!kept(0) && !kept(1) && kept(2), "{names:?}");
}

#[test]
fn a_run_that_cannot_write_writes_no_more() {
    let folder = tempfile::tempdir().unwrap();
    let blocked = folder.path().join("audit");
    fs::write(&blocked, "a file where the folder would be").unwrap();
    let file = AuditFile::new(blocked.clone(), START, 1);
    file.send(&filler(0, 10));
    fs::remove_file(&blocked).unwrap();
    file.send(&filler(1, 10));
    assert!(!blocked.exists(), "a gap would read as tampering");
}
