//! `deps`: dependency direction between workspace crates, banned external crates in each
//! crate's full normal dependency tree, and the TypeScript rule that only `@qordia/protocol`
//! talks to Tauri.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::failure::{self, Result};
use crate::layers::{self, Layer};
use crate::repo::{self, Metadata};

/// The resolved crate graph, by package id.
struct Graph<'m> {
    names: HashMap<&'m str, &'m str>,
    /// Normal (non-dev, non-build) dependencies of each package.
    normal: HashMap<&'m str, Vec<&'m str>>,
}

impl<'m> Graph<'m> {
    fn new(meta: &'m Metadata) -> Self {
        let normal = meta
            .resolve
            .nodes
            .iter()
            .map(|node| {
                let deps = node.deps.iter().filter(|d| d.is_normal());
                (node.id.as_str(), deps.map(|d| d.pkg.as_str()).collect())
            })
            .collect();
        Self {
            names: meta.names(),
            normal,
        }
    }

    fn name(&self, id: &'m str) -> &'m str {
        self.names.get(id).copied().unwrap_or(id)
    }

    /// Breadth-first walk from `start`; returns the dependency path to every banned crate.
    fn banned_paths(&self, start: &'m str, bans: &[&str]) -> Vec<String> {
        let mut parent: HashMap<&str, &str> = HashMap::new();
        let mut seen: HashSet<&str> = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        let mut found = Vec::new();
        // Each package is queued at most once, so the walk is bounded by the graph size.
        while let Some(id) = queue.pop_front() {
            if id != start && layers::is_banned(self.name(id), bans) {
                found.push(self.path(&parent, start, id));
                continue;
            }
            let unseen = self
                .deps_of(id)
                .iter()
                .copied()
                .filter(|dep| seen.insert(*dep));
            for dep in unseen {
                parent.insert(dep, id);
                queue.push_back(dep);
            }
        }
        found
    }

    fn deps_of(&self, id: &str) -> &[&'m str] {
        self.normal.get(id).map_or(&[], Vec::as_slice)
    }

    fn path(&self, parent: &HashMap<&str, &str>, start: &str, end: &'m str) -> String {
        let mut chain = vec![self.name(end)];
        let mut at = end;
        while let Some(&up) = parent.get(at) {
            if up == start || chain.len() > self.names.len() {
                break;
            }
            chain.push(self.name(up));
            at = up;
        }
        chain.push(self.name(start));
        chain.reverse();
        chain.join(" -> ")
    }
}

pub(crate) fn check(root: &Path) -> Result {
    let meta = Metadata::load(root)?;
    let mut violations = rust_violations(&meta);
    violations.extend(ts_violations(root)?);
    failure::from_violations("deps", &violations)
}

fn rust_violations(meta: &Metadata) -> Vec<String> {
    let graph = Graph::new(meta);
    let layer_by_id: HashMap<&str, Layer> = meta
        .members()
        .iter()
        .filter_map(|p| Some((p.id.as_str(), layers::layer_of(&p.name)?)))
        .collect();
    let mut violations = Vec::new();
    for package in meta.members() {
        let Some(layer) = layers::layer_of(&package.name) else {
            violations.push(format!(
                "{} is not in the layer table (crates/xtask/src/layers.rs); \
                 a new crate is an architecture change and needs an ADR",
                package.name
            ));
            continue;
        };
        violations.extend(edge_violations(meta, &layer_by_id, &package.id, layer));
        let bans = layers::banned_for(&package.name, layer);
        for path in graph.banned_paths(&package.id, bans) {
            violations.push(format!(
                "{} ({layer:?} layer) reaches a banned crate: {path}",
                package.name
            ));
        }
    }
    violations
}

/// Edges between workspace crates, of any kind (dev included), must point inward.
fn edge_violations(
    meta: &Metadata,
    layer_by_id: &HashMap<&str, Layer>,
    id: &str,
    layer: Layer,
) -> Vec<String> {
    let names = meta.names();
    let Some(node) = meta.resolve.nodes.iter().find(|n| n.id == id) else {
        return Vec::new();
    };
    node.deps
        .iter()
        .filter_map(|dep| {
            let inner = *layer_by_id.get(dep.pkg.as_str())?;
            let from = names.get(id).copied().unwrap_or(id);
            let to = names.get(dep.pkg.as_str()).copied().unwrap_or(&dep.pkg);
            (!layer.may_depend_on(inner)).then(|| {
                format!("{from} ({layer:?}) must not depend on {to} ({inner:?}): dependencies point inward only")
            })
        })
        .collect()
}

/// Only `@qordia/protocol` (and the shell itself) may depend on `@tauri-apps/*`.
fn ts_violations(root: &Path) -> Result<Vec<String>> {
    let mut violations = Vec::new();
    for file in repo::files(root)? {
        if !is_workspace_package_json(&file) {
            continue;
        }
        let json: serde_json::Value = serde_json::from_str(&repo::read(root, &file)?)?;
        let name = json
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&file);
        if layers::TAURI_JS_ALLOWED.contains(&name) {
            continue;
        }
        for section in ["dependencies", "devDependencies", "peerDependencies"] {
            let table = json.get(section).and_then(serde_json::Value::as_object);
            let deps = table.into_iter().flat_map(serde_json::Map::keys);
            for dep in deps.filter(|d| d.starts_with("@tauri-apps/")) {
                violations.push(format!(
                    "{name} depends on {dep}: only @qordia/protocol may talk to Tauri"
                ));
            }
        }
    }
    Ok(violations)
}

fn is_workspace_package_json(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    matches!(
        parts.as_slice(),
        [group, _, "package.json"] if ["apps", "packages", "modules", "examples"].contains(group)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph<'a>(edges: &[(&'a str, &'a str)]) -> Graph<'a> {
        let mut normal: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut names = HashMap::new();
        for &(from, to) in edges {
            normal.entry(from).or_default().push(to);
            names.insert(from, from);
            names.insert(to, to);
        }
        Graph { names, normal }
    }

    #[test]
    fn finds_banned_crates_deep_in_the_tree_with_their_path() {
        let g = graph(&[
            ("qordia-fdc3", "qordia-core"),
            ("qordia-core", "helper"),
            ("helper", "tokio"),
            ("tokio", "mio"),
        ]);
        let bans = layers::banned_for("qordia-fdc3", Layer::Domain);
        assert_eq!(
            g.banned_paths("qordia-fdc3", bans),
            vec!["qordia-fdc3 -> qordia-core -> helper -> tokio"]
        );
    }

    #[test]
    fn clean_trees_and_cycles_terminate_without_findings() {
        let g = graph(&[("a", "b"), ("b", "c"), ("c", "a")]);
        assert_eq!(g.banned_paths("a", &["tauri"]), Vec::<String>::new());
    }

    #[test]
    fn package_json_scope_is_the_workspace_globs() {
        assert!(is_workspace_package_json("packages/platform/package.json"));
        assert!(is_workspace_package_json("modules/dock/package.json"));
        assert!(!is_workspace_package_json("package.json"));
        assert!(!is_workspace_package_json(
            "packages/platform/node_modules/x/package.json"
        ));
    }
}
