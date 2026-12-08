//! `hygiene`: rules clippy cannot see. Every crate inherits the workspace lints and forbids
//! unsafe code in each crate root, except a `Sys` crate (ADR 0010); source files stay at 400 lines
//! or fewer; the `src/` of pure crates (types, core, domain) touches no I/O and no system clock
//! (see `purity`).

use std::path::Path;

use crate::failure::{self, Result};
use crate::layers::{self, Layer};
use crate::purity;
use crate::repo::{self, Metadata, Package};

const MAX_FILE_LINES: usize = 400;
const CODE_EXTENSIONS: [&str; 6] = ["rs", "ts", "tsx", "js", "mjs", "cjs"];
const FORBID_UNSAFE: &str = "#![forbid(unsafe_code)]";

pub(crate) fn check(root: &Path) -> Result {
    let meta = Metadata::load(root)?;
    let sys = sys_lints(&repo::read(root, "Cargo.toml")?);
    let mut violations = Vec::new();
    let mut pure_dirs = Vec::new();
    for package in meta.members() {
        let layer = layers::layer_of(&package.name);
        violations.extend(crate_violations(root, package, layer, sys.as_ref())?);
        if !layer.is_some_and(Layer::is_pure) {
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

/// `[lints] workspace = true` and `#![forbid(unsafe_code)]` in every lib, bin and build root of a
/// crate in `layer`. A `Sys` crate declares the lints `sys` instead (ADR 0010).
fn crate_violations(
    root: &Path,
    package: &Package,
    layer: Option<Layer>,
    sys: Option<&toml::Value>,
) -> Result<Vec<String>> {
    let manifest = std::fs::read_to_string(&package.manifest_path)?;
    if layer == Some(Layer::Sys) {
        return Ok(if declares(&manifest, sys) {
            Vec::new()
        } else {
            let rule = "the workspace lints, with `unsafe_code = \"deny\"`";
            vec![format!("{}: Cargo.toml must declare {rule}", package.name)]
        });
    }
    let mut violations = Vec::new();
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

/// The `[lints]` a `Sys` crate declares, from the workspace's `Cargo.toml`: the workspace lints,
/// with unsafe code denied rather than forbidden (ADR 0010).
fn sys_lints(workspace: &str) -> Option<toml::Value> {
    let mut doc = workspace.parse::<toml::Table>().ok()?;
    let mut lints = doc.remove("workspace")?.as_table_mut()?.remove("lints")?;
    let rust = lints.get_mut("rust")?.as_table_mut()?;
    rust.insert("unsafe_code".to_owned(), "deny".into());
    Some(lints)
}

/// The `[lints]` of the crate whose `Cargo.toml` is `manifest`.
fn lints(manifest: &str) -> Option<toml::Value> {
    manifest.parse::<toml::Table>().ok()?.remove("lints")
}

/// Whether `manifest` declares exactly the lints `expected`.
fn declares(manifest: &str, expected: Option<&toml::Value>) -> bool {
    expected.is_some_and(|expected| lints(manifest).as_ref() == Some(expected))
}

fn inherits_workspace_lints(manifest: &str) -> bool {
    let lints = lints(manifest);
    let workspace = lints.as_ref().and_then(|lints| lints.get("workspace"));
    workspace.and_then(toml::Value::as_bool).unwrap_or(false)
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
    fn a_sys_crate_declares_the_workspace_lints_with_unsafe_code_denied() {
        let workspace = r#"
            [workspace.lints.rust]
            unsafe_code = "forbid"
            missing_docs = "warn"
            [workspace.lints.clippy]
            pedantic = { level = "deny", priority = -1 }
        "#;
        let sys = sys_lints(workspace);
        let declared = r#"
            [lints.rust]
            unsafe_code = "deny"
            missing_docs = "warn"
            [lints.clippy]
            pedantic = { level = "deny", priority = -1 }
        "#;
        assert!(declares(declared, sys.as_ref()));
        let drifted = declared.replace("warn", "allow");
        assert!(!declares(&drifted, sys.as_ref()));
        assert!(!declares("[lints]\nworkspace = true\n", sys.as_ref()));
        assert!(!declares(declared, None));
        assert_eq!(sys_lints("[package]\nname = \"x\"\n"), None);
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
