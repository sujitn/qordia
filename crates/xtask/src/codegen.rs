//! `codegen`: JSON Schemas in `schemas/` become Rust types in `qordia-types` (typify) and
//! TypeScript types in `@qordia/protocol` (json-schema-to-typescript). The output is
//! committed; `cargo xtask check codegen` fails when it no longer matches the schemas.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::failure::{self, Context, Failure, Result};
use crate::process;
use crate::repo::{self, extension};

const RUST_DIR: &str = "crates/qordia-types/src/generated";
const TS_DIR: &str = "packages/protocol/src/generated";
const SCRATCH_DIR: &str = "target/xtask/codegen";

/// One generated file: repo-relative path and expected contents (LF line endings).
struct Output {
    path: String,
    text: String,
}

/// `cargo xtask codegen`: regenerates every output and deletes orphaned ones.
pub(crate) fn write(root: &Path) -> Result {
    let outputs = render(root)?;
    let expected: BTreeSet<&str> = outputs.iter().map(|o| o.path.as_str()).collect();
    for dir in [RUST_DIR, TS_DIR] {
        fs::create_dir_all(root.join(dir)).context(format!("cannot create {dir}"))?;
        for orphan in existing(root, dir)?
            .iter()
            .filter(|f| !expected.contains(f.as_str()))
        {
            fs::remove_file(root.join(orphan)).context(format!("cannot remove {orphan}"))?;
            eprintln!("removed {orphan}");
        }
    }
    for output in &outputs {
        fs::write(root.join(&output.path), &output.text)
            .context(format!("cannot write {}", output.path))?;
        eprintln!("wrote {}", output.path);
    }
    Ok(())
}

/// `cargo xtask check codegen`: the committed output must match a fresh render.
pub(crate) fn check(root: &Path) -> Result {
    let outputs = render(root)?;
    let mut violations = Vec::new();
    for output in &outputs {
        match fs::read_to_string(root.join(&output.path)) {
            Ok(text) if text.replace("\r\n", "\n") == output.text => {}
            Ok(_) => violations.push(format!("{} is stale", output.path)),
            Err(_) => violations.push(format!("{} is missing", output.path)),
        }
    }
    let expected: BTreeSet<&str> = outputs.iter().map(|o| o.path.as_str()).collect();
    for dir in [RUST_DIR, TS_DIR] {
        for file in existing(root, dir)?
            .iter()
            .filter(|f| !expected.contains(f.as_str()))
        {
            violations.push(format!("{file} is not generated from any schema"));
        }
    }
    if !violations.is_empty() {
        violations.push("run `cargo xtask codegen` and commit the result".to_owned());
    }
    failure::from_violations("codegen", &violations)
}

/// Files directly inside an output directory, repo-relative.
fn existing(root: &Path, dir: &str) -> Result<Vec<String>> {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return Ok(Vec::new());
    };
    let mut files = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        files.push(format!("{dir}/{name}"));
    }
    Ok(files)
}

fn render(root: &Path) -> Result<Vec<Output>> {
    let schemas: Vec<String> = repo::files(root)?
        .into_iter()
        .filter(|f| f.starts_with("schemas/") && extension(f) == "json")
        .collect();
    let mut outputs = Vec::with_capacity(schemas.len() * 2 + 2);
    let mut modules = Vec::with_capacity(schemas.len());
    for schema in &schemas {
        let module = module_name(schema);
        let rust = rustfmt(root, &module, &rust_types(root, schema)?)?;
        outputs.push(Output {
            path: format!("{RUST_DIR}/{module}.rs"),
            text: rust,
        });
        let ts = process::capture("node", &["tools/codegen-ts.mjs", schema], root)?;
        outputs.push(Output {
            path: format!("{TS_DIR}/{}.ts", ts_file_stem(&module)),
            text: ts.replace("\r\n", "\n"),
        });
        modules.push(module);
    }
    outputs.push(Output {
        path: format!("{RUST_DIR}/mod.rs"),
        text: rustfmt(root, "mod", &rust_mod(&modules))?,
    });
    outputs.push(Output {
        path: format!("{TS_DIR}/index.ts"),
        text: ts_index(&modules),
    });
    Ok(outputs)
}

/// `schemas/ipc/open.v1.json` becomes `ipc_open_v1`.
fn module_name(schema: &str) -> String {
    let stem = schema.strip_prefix("schemas/").unwrap_or(schema);
    let stem = stem.strip_suffix(".json").unwrap_or(stem);
    stem.replace(['/', '.', '-'], "_")
}

fn ts_file_stem(module: &str) -> String {
    module.replace('_', "-")
}

fn rust_types(root: &Path, schema: &str) -> Result<String> {
    let text = repo::read(root, schema)?;
    let root_schema: schemars::schema::RootSchema =
        serde_json::from_str(&text).context(format!("{schema} is not a valid JSON Schema"))?;
    let mut space = typify::TypeSpace::new(&typify::TypeSpaceSettings::default());
    space
        .add_root_schema(root_schema)
        .context(format!("typify rejected {schema}"))?;
    let tokens = space
        .to_stream()
        .context(format!("typify failed on {schema}"))?;
    let file: syn::File = syn::parse2(tokens).context("typify produced invalid Rust")?;
    let header = format!("// @generated by `cargo xtask codegen` from {schema}. Do not edit.\n\n");
    Ok(header + &prettyplease::unparse(&file))
}

fn rust_mod(modules: &[String]) -> String {
    let mut text = String::from(
        "//! Generated from `schemas/` by `cargo xtask codegen`. Do not edit.\n\
         // typify's output follows its own conventions; lints are relaxed for generated code only.\n\
         #![allow(missing_docs, clippy::pedantic)]\n\n",
    );
    text.extend(modules.iter().map(|m| format!("pub mod {m};\n")));
    text
}

fn ts_index(modules: &[String]) -> String {
    let mut text = String::from("/* @generated by `cargo xtask codegen`. Do not edit. */\n\n");
    text.extend(
        modules
            .iter()
            .map(|m| format!("export type * from './{}';\n", ts_file_stem(m))),
    );
    text
}

/// Formats through a scratch file so the output matches `cargo fmt` exactly.
fn rustfmt(root: &Path, name: &str, source: &str) -> Result<String> {
    let dir = root.join(SCRATCH_DIR);
    fs::create_dir_all(&dir).context(format!("cannot create {SCRATCH_DIR}"))?;
    let path = dir.join(format!("{name}.rs"));
    fs::write(&path, source).context(format!("cannot write {}", path.display()))?;
    let file = path.to_string_lossy().into_owned();
    process::run("rustfmt", &["--edition", "2024", &file], root)
        .map_err(|f| Failure::new(format!("rustfmt rejected generated {name}.rs: {f}")))?;
    let formatted = fs::read_to_string(&path).context(format!("cannot read {file}"))?;
    Ok(formatted.replace("\r\n", "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_names_follow_the_schema_path() {
        assert_eq!(module_name("schemas/error.v1.json"), "error_v1");
        assert_eq!(
            module_name("schemas/ipc/open-app.v1.json"),
            "ipc_open_app_v1"
        );
        assert_eq!(ts_file_stem("ipc_open_app_v1"), "ipc-open-app-v1");
    }

    #[test]
    fn index_files_list_every_module() {
        let modules = vec!["error_v1".to_owned(), "manifest_v1".to_owned()];
        assert!(rust_mod(&modules).ends_with("pub mod error_v1;\npub mod manifest_v1;\n"));
        assert!(ts_index(&modules).contains("export type * from './manifest-v1';\n"));
    }
}
