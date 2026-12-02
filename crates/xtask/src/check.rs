//! `cargo xtask check [STEP...]`: every quality gate, in order from fast to slow. All
//! selected steps run; the summary lists each result and the exit code is non-zero if any
//! step failed.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::failure::{Failure, Result};
use crate::{codegen, coverage, deps, hygiene, process};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Fmt,
    Hygiene,
    Deps,
    Codegen,
    Clippy,
    Machete,
    Deny,
    Jscpd,
    Test,
}

const STEPS: [Step; 9] = [
    Step::Fmt,
    Step::Hygiene,
    Step::Deps,
    Step::Codegen,
    Step::Clippy,
    Step::Machete,
    Step::Deny,
    Step::Jscpd,
    Step::Test,
];

impl Step {
    const fn name(self) -> &'static str {
        match self {
            Self::Fmt => "fmt",
            Self::Hygiene => "hygiene",
            Self::Deps => "deps",
            Self::Codegen => "codegen",
            Self::Clippy => "clippy",
            Self::Machete => "machete",
            Self::Deny => "deny",
            Self::Jscpd => "jscpd",
            Self::Test => "test",
        }
    }

    fn run(self, root: &Path) -> Result {
        let clippy = [
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ];
        match self {
            Self::Fmt => process::run("cargo", &["fmt", "--all", "--check"], root),
            Self::Hygiene => hygiene::check(root),
            Self::Deps => deps::check(root),
            Self::Codegen => codegen::check(root),
            Self::Clippy => process::run("cargo", &clippy, root),
            Self::Machete => process::run("cargo", &["machete"], root),
            Self::Deny => process::run("cargo", &["deny", "check"], root),
            Self::Jscpd => {
                process::run("pnpm", &["exec", "jscpd", "--config", ".jscpd.json"], root)
            }
            Self::Test => coverage::check(root),
        }
    }
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result {
    let steps = select(args)?;
    let mut results = Vec::with_capacity(steps.len());
    for step in steps {
        eprintln!("\n==> {}", step.name());
        let started = Instant::now();
        let outcome = step.run(root);
        if let Err(failure) = &outcome {
            eprintln!("FAILED {}: {failure}", step.name());
        }
        results.push((step, outcome.is_ok(), started.elapsed()));
    }
    summarize(&results)
}

fn select(args: &[String]) -> Result<Vec<Step>> {
    if args.is_empty() {
        return Ok(STEPS.to_vec());
    }
    args.iter()
        .map(|arg| {
            STEPS.into_iter().find(|s| s.name() == arg).ok_or_else(|| {
                let names: Vec<&str> = STEPS.iter().map(|s| s.name()).collect();
                Failure::new(format!("unknown step `{arg}`; steps: {}", names.join(", ")))
            })
        })
        .collect()
}

fn summarize(results: &[(Step, bool, Duration)]) -> Result {
    eprintln!("\n==> summary");
    for (step, passed, elapsed) in results {
        let verdict = if *passed { "pass" } else { "FAIL" };
        eprintln!(
            "  {verdict}  {:<8} {:>6.1}s",
            step.name(),
            elapsed.as_secs_f64()
        );
    }
    let failed: Vec<&str> = results
        .iter()
        .filter(|(_, passed, _)| !passed)
        .map(|(step, _, _)| step.name())
        .collect();
    if failed.is_empty() {
        eprintln!("\nall {} step(s) passed", results.len());
        return Ok(());
    }
    Err(Failure::new(format!(
        "failed step(s): {}",
        failed.join(", ")
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arguments_selects_every_step_in_order() {
        assert_eq!(select(&[]).unwrap(), STEPS.to_vec());
    }

    #[test]
    fn steps_are_selected_by_name() {
        let args = ["deps".to_owned(), "clippy".to_owned()];
        assert_eq!(select(&args).unwrap(), vec![Step::Deps, Step::Clippy]);
        let error = select(&["nope".to_owned()]).unwrap_err().to_string();
        assert!(error.starts_with("unknown step `nope`; steps: fmt, hygiene"));
    }

    #[test]
    fn summary_fails_when_any_step_failed() {
        let ok = (Step::Fmt, true, Duration::ZERO);
        let bad = (Step::Deps, false, Duration::ZERO);
        assert!(summarize(&[ok]).is_ok());
        assert_eq!(
            summarize(&[ok, bad]).unwrap_err().to_string(),
            "failed step(s): deps"
        );
    }
}
