//! `cargo xtask check [STEP...]`: every quality gate, in order from fast to slow. All
//! selected steps run; the summary lists each result and the exit code is non-zero if any
//! step failed.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::failure::{Failure, Result};
use crate::{codegen, coverage, deps, hygiene, miri, process};

/// A gate and the name it is selected by.
type Step = (&'static str, fn(&Path) -> Result);

const STEPS: [Step; 10] = [
    ("fmt", |root| {
        process::run("cargo", &["fmt", "--all", "--check"], root)
    }),
    ("hygiene", hygiene::check),
    ("deps", deps::check),
    ("codegen", codegen::check),
    ("clippy", clippy),
    ("machete", |root| process::run("cargo", &["machete"], root)),
    ("deny", |root| {
        process::run("cargo", &["deny", "check"], root)
    }),
    ("jscpd", |root| {
        process::run("pnpm", &["exec", "jscpd", "--config", ".jscpd.json"], root)
    }),
    ("test", coverage::check),
    ("miri", miri::check),
];

/// Everything on this machine, then what `@qordia/testing` runs as WebAssembly.
fn clippy(root: &Path) -> Result {
    let scopes: [&[&str]; 2] = [
        &["--workspace", "--all-targets", "--all-features"],
        &["-p=qordia-adapter-wasm", "--target=wasm32-unknown-unknown"],
    ];
    scopes.into_iter().try_for_each(|scope| {
        let args = [&["clippy"], scope, &["--", "-D", "warnings"]].concat();
        process::run("cargo", &args, root)
    })
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result {
    let steps = select(args)?;
    let mut results = Vec::with_capacity(steps.len());
    for (name, gate) in steps {
        eprintln!("\n==> {name}");
        let started = Instant::now();
        let outcome = gate(root);
        if let Err(failure) = &outcome {
            eprintln!("FAILED {name}: {failure}");
        }
        results.push((name, outcome.is_ok(), started.elapsed()));
    }
    summarize(&results)
}

fn select(args: &[String]) -> Result<Vec<Step>> {
    if args.is_empty() {
        return Ok(STEPS.to_vec());
    }
    args.iter()
        .map(|arg| {
            STEPS
                .into_iter()
                .find(|(name, _)| name == arg)
                .ok_or_else(|| {
                    let names: Vec<&str> = STEPS.iter().map(|(name, _)| *name).collect();
                    Failure::new(format!("unknown step `{arg}`; steps: {}", names.join(", ")))
                })
        })
        .collect()
}

fn summarize(results: &[(&str, bool, Duration)]) -> Result {
    eprintln!("\n==> summary");
    for (name, passed, elapsed) in results {
        let verdict = if *passed { "pass" } else { "FAIL" };
        eprintln!("  {verdict}  {name:<8} {:>6.1}s", elapsed.as_secs_f64());
    }
    let failed: Vec<&str> = results
        .iter()
        .filter(|(_, passed, _)| !passed)
        .map(|(name, _, _)| *name)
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

    fn names(steps: &[Step]) -> Vec<&str> {
        steps.iter().map(|(name, _)| *name).collect()
    }

    #[test]
    fn no_arguments_selects_every_step_in_order() {
        assert_eq!(
            names(&select(&[]).unwrap()),
            [
                "fmt", "hygiene", "deps", "codegen", "clippy", "machete", "deny", "jscpd", "test",
                "miri"
            ]
        );
    }

    #[test]
    fn steps_are_selected_by_name() {
        let args = ["deps".to_owned(), "clippy".to_owned()];
        assert_eq!(names(&select(&args).unwrap()), ["deps", "clippy"]);
        let error = select(&["nope".to_owned()]).unwrap_err().to_string();
        assert!(error.starts_with("unknown step `nope`; steps: fmt, hygiene"));
    }

    #[test]
    fn summary_fails_when_any_step_failed() {
        let ok = ("fmt", true, Duration::ZERO);
        let bad = ("deps", false, Duration::ZERO);
        assert!(summarize(&[ok]).is_ok());
        assert_eq!(
            summarize(&[ok, bad]).unwrap_err().to_string(),
            "failed step(s): deps"
        );
    }
}
