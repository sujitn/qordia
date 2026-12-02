//! Spawning the external tools every check step drives.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::failure::{Context, Failure, Result};

/// Variables `cargo run` sets for xtask itself. Tools must not inherit them: cargo-machete,
/// for one, misreads its arguments when `CARGO_PKG_NAME` is set.
const CARGO_RUN_VARS: [&str; 4] = [
    "CARGO_PKG_",
    "CARGO_MANIFEST_",
    "CARGO_CRATE_",
    "CARGO_BIN_",
];

/// Builds a command. On Windows `pnpm` is a `.cmd` shim, which only `cmd` can start.
fn command(program: &str, args: &[&str], dir: &Path) -> Command {
    let mut cmd = if cfg!(windows) && program == "pnpm" {
        let mut shim = Command::new("cmd");
        shim.args(["/D", "/C", "pnpm"]);
        shim
    } else {
        Command::new(program)
    };
    let inherited = std::env::vars_os().map(|(key, _)| key);
    for key in inherited.filter(|k| is_cargo_run_var(&k.to_string_lossy())) {
        cmd.env_remove(key);
    }
    cmd.args(args).current_dir(dir);
    cmd
}

fn is_cargo_run_var(key: &str) -> bool {
    CARGO_RUN_VARS.iter().any(|prefix| key.starts_with(prefix)) || key == "CARGO_PRIMARY_PACKAGE"
}

fn describe(program: &str, args: &[&str]) -> String {
    format!("`{program} {}`", args.join(" "))
}

/// Runs a tool with its output shown to the user; fails on a non-zero exit.
pub(crate) fn run(program: &str, args: &[&str], dir: &Path) -> Result {
    run_with_env(program, args, dir, &[])
}

/// [`run`], with extra environment variables for the tool.
pub(crate) fn run_with_env(
    program: &str,
    args: &[&str],
    dir: &Path,
    env: &[(&str, &str)],
) -> Result {
    let what = describe(program, args);
    let status = command(program, args, dir)
        .envs(env.iter().copied())
        .status()
        .context(format!("could not start {what} (is it installed?)"))?;
    if status.success() {
        return Ok(());
    }
    Err(Failure::new(format!("{what} failed ({status})")))
}

/// Runs a tool and returns its stdout; stderr is shown to the user.
pub(crate) fn capture(program: &str, args: &[&str], dir: &Path) -> Result<String> {
    let what = describe(program, args);
    let output = command(program, args, dir)
        .stderr(Stdio::inherit())
        .output()
        .context(format!("could not start {what} (is it installed?)"))?;
    if !output.status.success() {
        return Err(Failure::new(format!("{what} failed ({})", output.status)));
    }
    String::from_utf8(output.stdout).context(format!("{what} printed invalid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_per_crate_cargo_variables_are_scrubbed() {
        assert!(is_cargo_run_var("CARGO_PKG_NAME"));
        assert!(is_cargo_run_var("CARGO_MANIFEST_DIR"));
        assert!(is_cargo_run_var("CARGO_PRIMARY_PACKAGE"));
        assert!(!is_cargo_run_var("CARGO_HOME"));
        assert!(!is_cargo_run_var("CARGO_TARGET_DIR"));
    }
}
