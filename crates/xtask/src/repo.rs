//! The repository: where it is, which files git knows about, and the Cargo metadata.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::failure::{Context, Failure, Result};
use crate::process;

/// Upper bound on files scanned (Power of 10, rule 2).
const MAX_FILES: usize = 50_000;

/// The repo root: two levels above this crate's manifest.
pub(crate) fn root() -> Result<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map(Path::to_path_buf)
        .ok_or_else(|| Failure::new("cannot locate the repository root"))
}

/// Repo-relative paths, with forward slashes, of tracked files plus untracked files that
/// are not ignored. Sorted, existing files only.
pub(crate) fn files(root: &Path) -> Result<Vec<String>> {
    let args = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ];
    let listing = process::capture("git", &args, root)?;
    let listed: Vec<&str> = listing
        .split('\0')
        .filter(|path| !path.is_empty())
        .take(MAX_FILES + 1)
        .collect();
    if listed.len() > MAX_FILES {
        return Err(Failure::new(format!(
            "more than {MAX_FILES} files; raise MAX_FILES in xtask if that is intended"
        )));
    }
    let mut files: Vec<String> = listed
        .into_iter()
        .filter(|path| root.join(path).is_file())
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

pub(crate) fn read(root: &Path, relative: &str) -> Result<String> {
    std::fs::read_to_string(root.join(relative)).context(format!("cannot read {relative}"))
}

/// The repo-relative file `relative`, parsed as JSON.
pub(crate) fn json(root: &Path, relative: &str) -> Result<serde_json::Value> {
    serde_json::from_str(&read(root, relative)?).context(format!("{relative} is not JSON"))
}

/// The lower-case extension of a repo-relative path, or `""`.
pub(crate) fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// `path` relative to `root`, with forward slashes, if it lies inside the repo.
pub(crate) fn relative(root: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(root).ok()?;
    Some(inner.to_string_lossy().replace('\\', "/"))
}

/// The subset of `cargo metadata` the checks read.
#[derive(Deserialize)]
pub(crate) struct Metadata {
    pub(crate) packages: Vec<Package>,
    pub(crate) workspace_members: Vec<String>,
    pub(crate) resolve: Resolve,
}

#[derive(Deserialize)]
pub(crate) struct Package {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) targets: Vec<Target>,
}

#[derive(Deserialize)]
pub(crate) struct Target {
    pub(crate) kind: Vec<String>,
    pub(crate) src_path: PathBuf,
}

#[derive(Deserialize)]
pub(crate) struct Resolve {
    pub(crate) nodes: Vec<Node>,
}

#[derive(Deserialize)]
pub(crate) struct Node {
    pub(crate) id: String,
    pub(crate) deps: Vec<NodeDep>,
}

#[derive(Deserialize)]
pub(crate) struct NodeDep {
    pub(crate) pkg: String,
    pub(crate) dep_kinds: Vec<DepKind>,
}

#[derive(Deserialize)]
pub(crate) struct DepKind {
    /// `None` for a normal dependency, `"dev"` or `"build"` otherwise.
    pub(crate) kind: Option<String>,
}

impl NodeDep {
    pub(crate) fn is_normal(&self) -> bool {
        self.dep_kinds.iter().any(|k| k.kind.is_none())
    }
}

impl Package {
    /// The directory holding this package's `Cargo.toml`.
    pub(crate) fn dir(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(&self.manifest_path)
    }
}

impl Metadata {
    /// Runs `cargo metadata` with every feature on, so optional deps are checked too.
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let args = ["metadata", "--format-version", "1", "--all-features"];
        let json = process::capture("cargo", &args, root)?;
        serde_json::from_str(&json).context("cannot parse `cargo metadata` output")
    }

    /// Workspace packages, in a stable order.
    pub(crate) fn members(&self) -> Vec<&Package> {
        let mut members: Vec<&Package> = self
            .packages
            .iter()
            .filter(|p| self.workspace_members.contains(&p.id))
            .collect();
        members.sort_by(|a, b| a.name.cmp(&b.name));
        members
    }

    /// Package name by id, for every package in the graph.
    pub(crate) fn names(&self) -> HashMap<&str, &str> {
        self.packages
            .iter()
            .map(|p| (p.id.as_str(), p.name.as_str()))
            .collect()
    }
}
