//! `codegen`: JSON Schemas in `schemas/` become Rust types in `qordia-types` (typify) and
//! TypeScript types in `@qordia/protocol` (json-schema-to-typescript). The FDC3 message
//! schemas in `schemas/ipc/fdc3/` become one Rust module (see `dacp`); TypeScript gets the same
//! types from `@finos/fdc3-schema`. `@qordia/protocol` also gets the Storage Protocol's limits and
//! standalone checks for its documents. It also bundles the `window.fdc3` preload from
//! `@qordia/sdk-fdc3` into the Tauri adapter, so building the runtime needs no Node. The output is
//! committed; `cargo xtask check codegen` fails when it no longer matches its sources, or when the
//! FDC3 copies differ from the published ones.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use typespace::TypespaceTrait;
use typespace::settings::ContainerType;

use crate::failure::{self, Context, Failure, Result};
use crate::repo::{self, extension};
use crate::{dacp, process, protocol};

const RUST_DIR: &str = "crates/qordia-types/src/generated";
const TS_DIR: &str = "packages/protocol/src/generated";
const PRELOAD_DIR: &str = "crates/qordia-adapter-tauri/src/generated";
/// Each directory that holds only generated output.
const OUTPUT_DIRS: [&str; 3] = [RUST_DIR, TS_DIR, PRELOAD_DIR];
const SCRATCH_DIR: &str = "target/xtask/codegen";

/// One generated file: repo-relative path and expected contents (LF line endings).
struct Output {
    path: String,
    text: String,
}

/// `cargo xtask codegen`: regenerates every output and deletes orphaned ones.
pub(crate) fn write(root: &Path) -> Result {
    let outputs = render(root, &repo::files(root)?)?;
    let expected: BTreeSet<&str> = outputs.iter().map(|o| o.path.as_str()).collect();
    for dir in OUTPUT_DIRS {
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
    let files = repo::files(root)?;
    let outputs = render(root, &files)?;
    let mut violations = Vec::new();
    for output in &outputs {
        match fs::read_to_string(root.join(&output.path)) {
            Ok(text) if text.replace("\r\n", "\n") == output.text => {}
            Ok(_) => violations.push(format!("{} is stale", output.path)),
            Err(_) => violations.push(format!("{} is missing", output.path)),
        }
    }
    let expected: BTreeSet<&str> = outputs.iter().map(|o| o.path.as_str()).collect();
    for dir in OUTPUT_DIRS {
        for file in existing(root, dir)?
            .iter()
            .filter(|f| !expected.contains(f.as_str()))
        {
            violations.push(format!("{file} is not generated from any source"));
        }
    }
    if !violations.is_empty() {
        violations.push("run `cargo xtask codegen` and commit the result".to_owned());
    }
    violations.extend(dacp::drift(root, &files)?);
    violations.extend(protocol::unstated(root)?);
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

fn render(root: &Path, files: &[String]) -> Result<Vec<Output>> {
    let fdc3 = format!("{}/", dacp::DIR);
    let schemas: Vec<&String> = files
        .iter()
        .filter(|f| f.starts_with("schemas/") && !f.starts_with(&fdc3) && extension(f) == "json")
        .collect();
    let mut outputs = Vec::with_capacity(schemas.len() * 2 + 6);
    let mut modules = Vec::with_capacity(schemas.len() + 1);
    for schema in schemas {
        let module = module_name(schema);
        let parsed = serde_json::from_str(&repo::read(root, schema)?)
            .context(format!("{schema} is not a valid JSON Schema"))?;
        let rust = rustfmt(root, &module, &rust_types(schema, parsed)?)?;
        outputs.push(Output {
            path: format!("{RUST_DIR}/{module}.rs"),
            text: rust,
        });
        outputs.push(Output {
            path: format!("{TS_DIR}/{}.ts", ts_file_stem(&module)),
            text: node(root, &["tools/codegen-ts.mjs", schema])?,
        });
        modules.push(module);
    }
    outputs.push(Output {
        path: format!("{TS_DIR}/index.ts"),
        text: ts_index(&modules),
    });
    outputs.push(Output {
        path: format!("{TS_DIR}/limits.ts"),
        text: protocol::typescript(root)?,
    });
    outputs.push(Output {
        path: format!("{TS_DIR}/checks.ts"),
        text: node(root, &["tools/codegen-checks.mjs"])?,
    });
    // TypeScript takes the FDC3 types from `@finos/fdc3-schema`, so they are Rust only.
    let bundle = serde_json::from_value(dacp::bundle(root, files)?)
        .context("the bundled FDC3 schema is not a valid JSON Schema")?;
    let rust = without_examples(&rust_types(dacp::DIR, bundle)?);
    outputs.push(Output {
        path: format!("{RUST_DIR}/{}.rs", dacp::MODULE),
        text: rustfmt(root, dacp::MODULE, &rust)?,
    });
    modules.push(dacp::MODULE.to_owned());
    modules.sort();
    outputs.push(Output {
        path: format!("{RUST_DIR}/mod.rs"),
        text: rustfmt(root, "mod", &rust_mod(&modules))?,
    });
    outputs.push(Output {
        path: format!("{PRELOAD_DIR}/preload.js"),
        text: node(root, &["tools/build-preload.mjs"])?,
    });
    Ok(outputs)
}

/// What a Node script in the repo prints, with LF line endings.
fn node(root: &Path, args: &[&str]) -> Result<String> {
    Ok(process::capture("node", args, root)?.replace("\r\n", "\n"))
}

/// `schemas/ipc/qordia/open.v1.json` becomes `ipc_qordia_open_v1`.
fn module_name(schema: &str) -> String {
    let stem = schema.strip_prefix("schemas/").unwrap_or(schema);
    let stem = stem.strip_suffix(".json").unwrap_or(stem);
    stem.replace(['/', '.', '-'], "_")
}

fn ts_file_stem(module: &str) -> String {
    module.replace('_', "-")
}

/// Rust types for `root_schema`, read from `schema`.
fn rust_types(schema: &str, root_schema: schemars::schema::RootSchema) -> Result<String> {
    let mut settings = typify::TypeSpaceSettings::default();
    // So checked models can hold generated types and still be compared, and maps iterate in
    // the same order every time.
    settings.map_typespace_settings(|s| {
        s.with_required_trait(TypespaceTrait::PartialEq)
            .with_required_trait(TypespaceTrait::Eq)
            .with_map_type(ContainerType::btree_map())
    });
    let mut space = typify::TypeSpace::new(&settings);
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

/// `rust` without the `(e.g. … etc.)` examples in its doc comments. FINOS's descriptions give
/// other vendors' products as examples, and Qordia's code names none.
fn without_examples(rust: &str) -> String {
    const START: &str = " (e.g. ";
    const END: &str = " etc.)";
    let line = |line: &str| match (line.find(START), line.find(END)) {
        (Some(start), Some(end)) if start < end && line.trim_start().starts_with("///") => {
            format!("{}{}", &line[..start], &line[end + END.len()..])
        }
        _ => line.to_owned(),
    };
    rust.lines().map(line).collect::<Vec<_>>().join(
        "
",
    ) + "
"
}

fn rust_mod(modules: &[String]) -> String {
    let mut text = String::from(
        "//! Generated from `schemas/` by `cargo xtask codegen`. Do not edit.\n\
         // typify's output follows its own conventions; lints are relaxed for generated code only.\n\
         #![allow(missing_docs, clippy::pedantic, clippy::large_enum_variant)]\n\n",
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
    fn examples_go_from_doc_comments_only() {
        let rust = "///The provider (e.g. A, B etc.).
///Its version (e.g. 5.3.0).
let x = \"y (e.g. z etc.)\";
";
        let expected = "///The provider.
///Its version (e.g. 5.3.0).
let x = \"y (e.g. z etc.)\";
";
        assert_eq!(without_examples(rust), expected);
    }

    #[test]
    fn module_names_follow_the_schema_path() {
        assert_eq!(module_name("schemas/error.v1.json"), "error_v1");
        assert_eq!(
            module_name("schemas/ipc/qordia/open-app.v1.json"),
            "ipc_qordia_open_app_v1"
        );
        assert_eq!(
            ts_file_stem("ipc_qordia_open_app_v1"),
            "ipc-qordia-open-app-v1"
        );
    }

    #[test]
    fn index_files_list_every_module() {
        let modules = vec!["error_v1".to_owned(), "manifest_v1".to_owned()];
        assert!(rust_mod(&modules).ends_with("pub mod error_v1;\npub mod manifest_v1;\n"));
        assert!(ts_index(&modules).contains("export type * from './manifest-v1';\n"));
    }
}
