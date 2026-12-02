//! The purity rule for types, core and domain crates: no file system, network, processes,
//! threads, environment or system clock. Files are parsed, so `use std::{fs, env}` and
//! aliases are seen the same as `std::fs`. `#[cfg(test)]` code is exempt; paths inside
//! macro invocations are not inspected.

use syn::UseTree;
use syn::visit::{self, Visit};

/// What pure code reaches only through ports.
const IMPURE: [&str; 7] = [
    "std::fs",
    "std::net",
    "std::process",
    "std::thread",
    "std::env",
    "std::time::SystemTime",
    "std::time::Instant",
];

/// The impure paths `source` names outside `#[cfg(test)]` code, sorted and deduplicated.
pub(crate) fn impure_paths(source: &str) -> syn::Result<Vec<String>> {
    let file = syn::parse_file(source)?;
    let mut paths = Paths::default();
    paths.visit_file(&file);
    let mut impure: Vec<String> = paths.0.into_iter().filter(|p| is_impure(p)).collect();
    impure.sort();
    impure.dedup();
    Ok(impure)
}

/// Every path a file names: `use` trees flattened, plus the paths in code and types.
#[derive(Default)]
struct Paths(Vec<String>);

impl<'ast> Visit<'ast> for Paths {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if !is_cfg_test(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        if !is_cfg_test(&function.attrs) {
            visit::visit_item_fn(self, function);
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if !is_cfg_test(&item.attrs) {
            self.0.extend(flatten(&item.tree));
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segments: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        self.0.push(segments.join("::"));
        visit::visit_path(self, path);
    }
}

fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg") && attr.parse_args::<syn::Ident>().is_ok_and(|i| i == "test")
    })
}

/// `use a::{b, c::{d as e}, f::*}` becomes `a::b`, `a::c::d` and `a::f::*`. A work-list,
/// not recursion (Power of 10, rule 1).
fn flatten(tree: &UseTree) -> Vec<String> {
    let mut paths = Vec::new();
    let mut work = vec![(String::new(), tree)];
    while let Some((prefix, tree)) = work.pop() {
        let join = |name: String| {
            if prefix.is_empty() {
                name
            } else {
                format!("{prefix}::{name}")
            }
        };
        match tree {
            UseTree::Path(p) => work.push((join(p.ident.to_string()), &*p.tree)),
            UseTree::Name(n) => paths.push(join(n.ident.to_string())),
            UseTree::Rename(r) => paths.push(join(r.ident.to_string())),
            UseTree::Glob(_) => paths.push(join("*".to_owned())),
            UseTree::Group(g) => work.extend(g.items.iter().map(|t| (prefix.clone(), t))),
        }
    }
    paths
}

/// A banned path or anything under it. `std` itself and globs that could pull a banned
/// item in unnamed (`std::*`, `std::time::*`) count too.
fn is_impure(path: &str) -> bool {
    let within = |path: &str, ban: &str| path == ban || path.starts_with(&format!("{ban}::"));
    match path.strip_suffix("::*") {
        Some(base) => IMPURE
            .iter()
            .any(|ban| within(base, ban) || ban.starts_with(&format!("{base}::"))),
        None => path == "std" || IMPURE.iter().any(|ban| within(path, ban)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impure(source: &str) -> Vec<String> {
        impure_paths(source).unwrap()
    }

    #[test]
    fn grouped_imports_and_aliases_are_seen() {
        let source = "use std::{collections::HashMap, fs, env as e};\nuse std as s;";
        assert_eq!(impure(source), ["std", "std::env", "std::fs"]);
    }

    #[test]
    fn globs_that_could_bring_banned_items_count() {
        assert_eq!(impure("use std::time::*;"), ["std::time::*"]);
        assert_eq!(impure("use std::*;"), ["std::*"]);
        assert_eq!(impure("use std::collections::*;"), Vec::<String>::new());
    }

    #[test]
    fn paths_in_code_count_but_pure_std_does_not() {
        let source = "fn f() -> u64 { let t = std::time::Instant::now(); 1 }\n\
                      use std::sync::Arc; use core::time::Duration;";
        assert_eq!(impure(source), ["std::time::Instant::now"]);
    }

    #[test]
    fn test_code_is_exempt() {
        let source = "#[cfg(test)] mod tests { use std::thread; }\n\
                      #[cfg(test)] use std::fs;\n\
                      #[cfg(any(test, feature = \"fakes\"))] mod fakes { use std::env; }";
        assert_eq!(impure(source), ["std::env"]);
    }
}
