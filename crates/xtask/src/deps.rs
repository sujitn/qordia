//! `deps`: dependency direction between workspace crates, banned external crates in each
//! crate's full normal dependency tree, and the TypeScript rule that only `@qordia/protocol`
//! talks to Tauri.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::failure::{self, Result};
use crate::layers::{self, Bans, Layer};
use crate::repo::{self, Metadata};

/// The resolved crate graph, by package id.
struct Graph<'m> {
    names: HashMap<&'m str, &'m str>,
    /// Each package's dependencies, flagged `true` for a normal (non-dev, non-build) edge.
    deps: HashMap<&'m str, Vec<(&'m str, bool)>>,
}

impl<'m> Graph<'m> {
    fn new(meta: &'m Metadata) -> Self {
        let deps = meta
            .resolve
            .nodes
            .iter()
            .map(|node| {
                let edges = node.deps.iter().map(|d| (d.pkg.as_str(), d.is_normal()));
                (node.id.as_str(), edges.collect())
            })
            .collect();
        Self {
            names: meta.names(),
            deps,
        }
    }

    fn name(&self, id: &'m str) -> &'m str {
        self.names.get(id).copied().unwrap_or(id)
    }

    fn edges(&self, id: &str) -> &[(&'m str, bool)] {
        self.deps.get(id).map_or(&[], Vec::as_slice)
    }

    /// The packages `id` depends on outside dev and build dependencies.
    fn normal_edges(&self, id: &str) -> impl Iterator<Item = &'m str> {
        let normal = self.edges(id).iter().filter(|(_, normal)| *normal);
        normal.map(|&(dep, _)| dep)
    }

    /// Every edge between workspace crates, dev and build included, must point inward. A crate's
    /// dev-dependency on itself, which turns on its own fakes for its tests, points nowhere.
    fn edge_violations(
        &self,
        id: &'m str,
        layer: Layer,
        layer_by_id: &HashMap<&str, Layer>,
    ) -> Vec<String> {
        self.edges(id)
            .iter()
            .filter(|&&(dep, _)| dep != id)
            .filter_map(|&(dep, _)| {
                let inner = *layer_by_id.get(dep)?;
                (!layer.may_depend_on(inner)).then(|| {
                    let (from, to) = (self.name(id), self.name(dep));
                    format!("{from} ({layer:?}) must not depend on {to} ({inner:?}): dependencies point inward only")
                })
            })
            .collect()
    }

    /// `id`'s own normal dependencies on an HTTP client library, unless it is the crate that makes
    /// the desk's clients.
    fn client_violations(&self, id: &'m str) -> Vec<String> {
        let name = self.name(id);
        if name == layers::HTTP_CLIENT_HOME {
            return Vec::new();
        }
        self.normal_edges(id)
            .map(|dep| self.name(dep))
            .filter(|dep| layers::is_banned(dep, &[layers::HTTP_CLIENTS]))
            .map(|dep| {
                let home = layers::HTTP_CLIENT_HOME;
                format!(
                    "{name} depends on {dep}: make HTTP clients with `Network` in {home} (ADR 0012)"
                )
            })
            .collect()
    }

    /// Breadth-first walk over normal edges from `start`; returns the dependency path to
    /// every banned crate.
    fn banned_paths(&self, start: &'m str, bans: Bans) -> Vec<String> {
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
            let unseen = self.normal_edges(id).filter(|dep| seen.insert(*dep));
            for dep in unseen {
                parent.insert(dep, id);
                queue.push_back(dep);
            }
        }
        found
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
    let members = meta.members();
    let layer_by_id: HashMap<&str, Layer> = members
        .iter()
        .filter_map(|p| Some((p.id.as_str(), layers::layer_of(&p.name)?)))
        .collect();
    let mut violations = Vec::new();
    for package in members {
        let Some(&layer) = layer_by_id.get(package.id.as_str()) else {
            violations.push(format!(
                "{} is not in the layer table (crates/xtask/src/layers.rs); \
                 a new crate is an architecture change and needs an ADR",
                package.name
            ));
            continue;
        };
        violations.extend(graph.edge_violations(&package.id, layer, &layer_by_id));
        violations.extend(graph.client_violations(&package.id));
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
    ) || matches!(parts.as_slice(), ["examples", "modules", _, "package.json"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph<'a>(edges: &[(&'a str, &'a str)]) -> Graph<'a> {
        let mut deps: HashMap<&str, Vec<(&str, bool)>> = HashMap::new();
        let mut names = HashMap::new();
        for &(from, to) in edges {
            deps.entry(from).or_default().push((to, true));
            names.insert(from, from);
            names.insert(to, to);
        }
        Graph { names, deps }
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
    fn workspace_edges_must_point_inward() {
        let g = graph(&[
            ("qordia-fdc3", "qordia-core"),
            ("qordia-fdc3", "qordia-adapter-sqlite"),
            ("qordia-runtime", "qordia-runtime"),
        ]);
        let layer_by_id = HashMap::from([
            ("qordia-fdc3", Layer::Domain),
            ("qordia-core", Layer::Core),
            ("qordia-adapter-sqlite", Layer::Adapter),
            ("qordia-runtime", Layer::Runtime),
        ]);
        let runtime = g.edge_violations("qordia-runtime", Layer::Runtime, &layer_by_id);
        assert_eq!(runtime, Vec::<String>::new());
        assert_eq!(
            g.edge_violations("qordia-fdc3", Layer::Domain, &layer_by_id),
            vec![
                "qordia-fdc3 (Domain) must not depend on qordia-adapter-sqlite (Adapter): \
                 dependencies point inward only"
            ]
        );
    }

    #[test]
    fn only_the_http_adapter_depends_on_an_http_client() {
        let g = graph(&[
            ("qordia-adapter-http", "reqwest"),
            ("qordia-state-server", "qordia-adapter-http"),
            ("qordia-adapter-sqlite", "hyper-util"),
        ]);
        assert_eq!(
            g.client_violations("qordia-adapter-http"),
            Vec::<String>::new()
        );
        assert_eq!(
            g.client_violations("qordia-state-server"),
            Vec::<String>::new()
        );
        assert_eq!(
            g.client_violations("qordia-adapter-sqlite"),
            vec![
                "qordia-adapter-sqlite depends on hyper-util: make HTTP clients with `Network` in \
                 qordia-adapter-http (ADR 0012)"
            ]
        );
    }

    #[test]
    fn clean_trees_and_cycles_terminate_without_findings() {
        let g = graph(&[("a", "b"), ("b", "c"), ("c", "a")]);
        assert_eq!(g.banned_paths("a", &[&["tauri"]]), Vec::<String>::new());
    }

    #[test]
    fn package_json_scope_is_the_workspace_globs() {
        assert!(is_workspace_package_json("packages/platform/package.json"));
        assert!(is_workspace_package_json("modules/dock/package.json"));
        assert!(!is_workspace_package_json("package.json"));
        assert!(!is_workspace_package_json(
            "packages/platform/node_modules/x/package.json"
        ));
        let root = crate::repo::root().unwrap();
        let workspace = std::fs::read_to_string(root.join("pnpm-workspace.yaml")).unwrap();
        let globs = workspace
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- "));
        for glob in globs {
            let file = format!("{}/package.json", glob.replace('*', "x"));
            assert!(is_workspace_package_json(&file), "{file}");
        }
    }
}
