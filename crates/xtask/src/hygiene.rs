//! `hygiene`: rules clippy cannot see. Every crate inherits the workspace lints and forbids
//! unsafe code in each crate root; source files stay at 400 lines or fewer; the `src/` of
//! pure crates (types, core, domain) touches no I/O and no system clock (see `purity`).

use std::path::Path;

use crate::failure::{self, Result};
use crate::repo::{self, Metadata, Package};
use crate::{layers, purity};

const MAX_FILE_LINES: usize = 400;
const CODE_EXTENSIONS: [&str; 6] = ["rs", "ts", "tsx", "js", "mjs", "cjs"];
const FORBID_UNSAFE: &str = "#![forbid(unsafe_code)]";

pub(crate) fn check(root: &Path) -> Result {
    let meta = Metadata::load(root)?;
    let mut violations = Vec::new();
    let mut pure_dirs = Vec::new();
    for package in meta.members() {
        violations.extend(crate_violations(root, package)?);
        if !layers::layer_of(&package.name).is_some_and(layers::Layer::is_pure) {
            continue;
        }
        // A pure crate we cannot place would silently skip the purity rules, so fail instead.
        match repo::relative(root, package.dir()) {
            Some(dir) => pure_dirs.push(format!("{dir}/src/")),
            None => violations.push(format!(
                "{}: {} is outside the repo root {}",
                package.name,
                package.dir().display(),
                root.display()
            )),
        }
    }
    for file in repo::files(root)? {
        if !is_code(&file) {
            continue;
        }
        let text = repo::read(root, &file)?;
        let pure = pure_dirs.iter().any(|dir| file.starts_with(dir.as_str()));
        violations.extend(file_violations(&file, &text, pure));
    }
    failure::from_violations("hygiene", &violations)
}

/// `[lints] workspace = true` and `#![forbid(unsafe_code)]` in every lib, bin and build root.
fn crate_violations(root: &Path, package: &Package) -> Result<Vec<String>> {
    let mut violations = Vec::new();
    let manifest = std::fs::read_to_string(&package.manifest_path)?;
    if !inherits_workspace_lints(&manifest) {
        violations.push(format!(
            "{}: Cargo.toml must contain `[lints] workspace = true`",
            package.name
        ));
    }
    let roots = package.targets.iter().filter(|t| {
        t.kind
            .iter()
            .any(|k| matches!(k.as_str(), "lib" | "bin" | "proc-macro" | "custom-build"))
    });
    for target in roots {
        let text = std::fs::read_to_string(&target.src_path)?;
        if !text.contains(FORBID_UNSAFE) {
            let path = repo::relative(root, &target.src_path).unwrap_or_default();
            violations.push(format!("{path}: crate root must contain `{FORBID_UNSAFE}`"));
        }
    }
    Ok(violations)
}

fn inherits_workspace_lints(manifest: &str) -> bool {
    let Ok(doc) = manifest.parse::<toml::Table>() else {
        return false;
    };
    doc.get("lints")
        .and_then(|lints| lints.get("workspace"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

fn is_code(file: &str) -> bool {
    let generated = file.contains("/generated/");
    !generated && CODE_EXTENSIONS.contains(&repo::extension(file).as_str())
}

fn file_violations(file: &str, text: &str, pure: bool) -> Vec<String> {
    let mut violations = Vec::new();
    let lines = text.lines().count();
    if lines > MAX_FILE_LINES {
        violations.push(format!(
            "{file}: {lines} lines, more than {MAX_FILE_LINES}; split it by concept"
        ));
    }
    if !pure || repo::extension(file) != "rs" {
        return violations;
    }
    match purity::impure_paths(text) {
        Ok(paths) => violations.extend(paths.into_iter().map(|path| {
            format!("{file}: `{path}` in a pure crate; reach side effects through a port")
        })),
        Err(error) => violations.push(format!("{file}: cannot parse: {error}")),
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_lints_must_be_inherited() {
        assert!(inherits_workspace_lints("[lints]\nworkspace = true\n"));
        assert!(!inherits_workspace_lints("[package]\nname = \"x\"\n"));
        assert!(!inherits_workspace_lints("[lints]\nworkspace = false\n"));
        assert!(!inherits_workspace_lints("not toml ["));
    }

    #[test]
    fn code_files_exclude_generated_output() {
        assert!(is_code("crates/qordia-core/src/lib.rs"));
        assert!(is_code("packages/platform/src/index.ts"));
        assert!(!is_code("crates/qordia-types/src/generated/error_v1.rs"));
        assert!(!is_code("schemas/error.v1.json"));
    }

    #[test]
    fn long_files_fail() {
        let text = "x\n".repeat(MAX_FILE_LINES + 1);
        assert_eq!(file_violations("a.ts", &text, false).len(), 1);
        let at_limit = file_violations("a.ts", &"x\n".repeat(MAX_FILE_LINES), false);
        assert_eq!(at_limit, Vec::<String>::new());
    }

    #[test]
    fn impure_paths_fail_only_in_pure_crates() {
        let text = "use std::{fs, sync::Arc};";
        let pure = file_violations("crates/qordia-fdc3/src/lib.rs", text, true);
        assert_eq!(
            pure,
            [
                "crates/qordia-fdc3/src/lib.rs: `std::fs` in a pure crate; reach side effects through a port"
            ]
        );
        let impure_crate = file_violations("crates/qordia-runtime/src/lib.rs", text, false);
        assert_eq!(impure_crate, Vec::<String>::new());
        assert_eq!(file_violations("a.rs", "fn (", true).len(), 1);
    }
}
