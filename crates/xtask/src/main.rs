//! Repo automation for Qordia.
//!
//! - `cargo xtask check [--except] [STEP...]` runs every quality gate (see `check.rs`).
//! - `cargo xtask codegen` regenerates Rust and TypeScript types from `schemas/`.
//!
//! Output goes to stderr, like cargo's own status lines.
#![forbid(unsafe_code)]

mod check;
mod codegen;
mod coverage;
mod dacp;
mod deps;
mod failure;
mod hygiene;
mod layers;
mod miri;
mod policy;
mod process;
mod protocol;
mod purity;
mod repo;
mod shared;

use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask <command>

commands:
  check [--except] [STEP...]
           run quality gates: fmt, hygiene, deps, codegen, clippy, machete, deny, jscpd, test,
           miri (all of them when no step is named, or all but those after --except)
  codegen  regenerate Rust and TypeScript types from schemas/";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = repo::root().and_then(|root| match args.split_first() {
        Some((command, steps)) if command == "check" => check::run(&root, steps),
        Some((command, [])) if command == "codegen" => codegen::write(&root),
        _ => Err(failure::Failure::new(USAGE)),
    });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("\nerror: {failure}");
            ExitCode::FAILURE
        }
    }
}
