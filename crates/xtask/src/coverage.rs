//! `test`: runs every Rust test once under `cargo llvm-cov`, then the doc tests, then holds
//! each crate with a floor (core and domain: 90% of lines) to it.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::failure::{self, Context, Result};
use crate::layers;
use crate::process;
use crate::repo::Metadata;

const SUMMARY: &str = "target/llvm-cov/summary.json";

#[derive(Deserialize)]
struct Report {
    data: Vec<Export>,
}

#[derive(Deserialize)]
struct Export {
    files: Vec<FileCoverage>,
}

#[derive(Deserialize)]
struct FileCoverage {
    filename: PathBuf,
    summary: Summary,
}

#[derive(Deserialize)]
struct Summary {
    lines: Lines,
}

#[derive(Clone, Copy, Default, Deserialize)]
struct Lines {
    count: u64,
    covered: u64,
}

pub(crate) fn check(root: &Path) -> Result {
    fs::create_dir_all(root.join("target/llvm-cov")).context("cannot create target/llvm-cov")?;
    let llvm_cov = [
        "llvm-cov",
        "--workspace",
        "--all-features",
        "--json",
        "--summary-only",
        "--output-path",
        SUMMARY,
    ];
    process::run("cargo", &llvm_cov, root)?;
    process::run(
        "cargo",
        &["test", "--workspace", "--all-features", "--doc"],
        root,
    )?;
    let json = fs::read_to_string(root.join(SUMMARY)).context(format!("cannot read {SUMMARY}"))?;
    let report: Report =
        serde_json::from_str(&json).context("cannot parse the coverage summary")?;
    let files: Vec<&FileCoverage> = report.data.iter().flat_map(|e| &e.files).collect();
    let meta = Metadata::load(root)?;
    let members = meta.members();
    let mut violations = Vec::new();
    // Crates without data pass as "n/a", so a report matching no crate would pass silently.
    if !files
        .iter()
        .any(|f| members.iter().any(|p| f.filename.starts_with(p.dir())))
    {
        violations.push(format!("{SUMMARY} has no data for any workspace crate"));
    }
    eprintln!("\n  line coverage (floor)");
    for package in members {
        let Some(floor) = layers::layer_of(&package.name).and_then(layers::Layer::coverage_floor)
        else {
            continue;
        };
        let lines = lines_under(&files, package.dir());
        let (line, violation) = evaluate(&package.name, lines, floor);
        eprintln!("  {line}");
        violations.extend(violation);
    }
    failure::from_violations("coverage", &violations)
}

fn lines_under(files: &[&FileCoverage], dir: &Path) -> Lines {
    files
        .iter()
        .filter(|f| f.filename.starts_with(dir))
        .fold(Lines::default(), |sum, f| Lines {
            count: sum.count + f.summary.lines.count,
            covered: sum.covered + f.summary.lines.covered,
        })
}

/// A report line and, when the crate is below its floor, a violation. Crates with no
/// instrumented lines yet (M0 stubs) pass as "n/a".
fn evaluate(name: &str, lines: Lines, floor_permille: u64) -> (String, Option<String>) {
    let floor = percent(floor_permille);
    if lines.count == 0 {
        return (format!("{name:<24} n/a (no code yet)  ({floor})"), None);
    }
    let permille = lines.covered * 1000 / lines.count;
    let line = format!(
        "{name:<24} {:>6} of {} lines  ({floor})",
        percent(permille),
        lines.count
    );
    let violation = (permille < floor_permille).then(|| {
        format!(
            "{name}: line coverage {} is below {floor}",
            percent(permille)
        )
    });
    (line, violation)
}

fn percent(permille: u64) -> String {
    format!("{}.{}%", permille / 10, permille % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crates_below_their_floor_fail() {
        let low = Lines {
            count: 100,
            covered: 89,
        };
        let (_, violation) = evaluate("qordia-core", low, 900);
        assert_eq!(
            violation.as_deref(),
            Some("qordia-core: line coverage 89.0% is below 90.0%")
        );
        let ok = Lines {
            count: 1000,
            covered: 900,
        };
        assert_eq!(evaluate("qordia-core", ok, 900).1, None);
    }

    #[test]
    fn stubs_without_code_pass() {
        let (line, violation) = evaluate("qordia-fdc3", Lines::default(), 900);
        assert!(line.contains("n/a"));
        assert_eq!(violation, None);
    }

    #[test]
    fn files_are_attributed_to_the_crate_directory() {
        let file = |path: &str, count, covered| FileCoverage {
            filename: PathBuf::from(path),
            summary: Summary {
                lines: Lines { count, covered },
            },
        };
        let a = file("/r/crates/qordia-core/src/lib.rs", 10, 9);
        let b = file("/r/crates/qordia-core-extra/src/lib.rs", 10, 0);
        let lines = lines_under(&[&a, &b], Path::new("/r/crates/qordia-core"));
        assert_eq!((lines.count, lines.covered), (10, 9));
    }
}
