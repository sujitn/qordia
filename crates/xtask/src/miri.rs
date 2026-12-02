//! `miri`: the tests of the core and domain crates under Miri, which catches undefined
//! behaviour in the code they run, std and dependencies included.

use std::path::Path;

use crate::failure::Result;
use crate::layers::{self, Layer};
use crate::process;
use crate::repo::Metadata;

/// Pinned like `rust-toolchain.toml`, so new Miri checks never break CI unannounced. It needs
/// the `miri` and `rust-src` components.
const TOOLCHAIN: &str = "+nightly-2026-10-03";

/// Miri interprets every step, so property tests run a few cases each. Miri hides the host
/// environment, so proptest's settings are forwarded explicitly. Isolation stays strict:
/// with failure persistence off, proptest touches no files.
const ENV: [(&str, &str); 3] = [
    ("PROPTEST_CASES", "4"),
    ("PROPTEST_DISABLE_FAILURE_PERSISTENCE", "true"),
    (
        "MIRIFLAGS",
        "-Zmiri-env-forward=PROPTEST_CASES -Zmiri-env-forward=PROPTEST_DISABLE_FAILURE_PERSISTENCE",
    ),
];

pub(crate) fn check(root: &Path) -> Result {
    let meta = Metadata::load(root)?;
    let crates: Vec<&str> = meta
        .members()
        .into_iter()
        .filter(|p| matches!(layers::layer_of(&p.name), Some(Layer::Core | Layer::Domain)))
        .map(|p| p.name.as_str())
        .collect();
    process::run_with_env("cargo", &args(&crates), root, &ENV)
}

fn args<'a>(crates: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![TOOLCHAIN, "miri", "test", "--all-features"];
    for name in crates {
        args.extend(["-p", name]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_selected_crate_is_passed_to_cargo_miri() {
        let args = args(&["qordia-core", "qordia-windows"]);
        assert_eq!(
            args,
            [
                TOOLCHAIN,
                "miri",
                "test",
                "--all-features",
                "-p",
                "qordia-core",
                "-p",
                "qordia-windows"
            ]
        );
    }
}
