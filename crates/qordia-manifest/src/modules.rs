//! The modules a desk lists: where each comes from, the most it may have, and what the desk sets
//! for it. What each module is and asks for is in its own manifest, which the runtime loads.

use std::collections::BTreeMap;

use qordia_core::Limit;
use qordia_types::manifest_v1 as record;
use url::Url;

use crate::check::{SPLIT, within};
use crate::error::{Issue, Issues};
use crate::hotkey::Hotkey;
use crate::integrity::Integrity;
use crate::location::{Base, is_loopback};
use crate::model::{ModuleEntry, ModuleSource};

/// npm's own cap on a package name, in bytes.
const PACKAGE_NAME_BYTES: usize = 214;

const PIN_FIX: &str = "give the URL of the module's .tgz as `source`, and its `integrity`, as `npm view <package> dist.tarball dist.integrity` prints them";

/// The packages of Qordia's own modules, which a desk without a `modules` list gets, in order.
/// The launcher is first, so its command is the desk's home: the first in the tray menu.
pub const FIRST_PARTY: [&str; 4] = [
    "@qordia/launcher",
    "@qordia/intent-resolver",
    "@qordia/notification-center",
    "@qordia/dock",
];

/// The package of Qordia's inspector, which a desk started with `--dev` gets after the modules
/// it lists.
pub const INSPECTOR: &str = "@qordia/inspector";

/// The modules listed, in order, or Qordia's own when the manifest has no `modules` list.
pub(crate) fn modules(
    records: Option<&record::Modules>,
    base: &Base,
    issues: &mut Issues,
) -> Vec<ModuleEntry> {
    let Some(records) = records else {
        return FIRST_PARTY.map(ModuleEntry::package).into();
    };
    if !within("modules", records.len(), Limit::Modules, SPLIT, issues) {
        return Vec::new();
    }
    let mut modules: Vec<ModuleEntry> = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
        let Some(module) = module(i, record, base, issues) else {
            continue;
        };
        if modules.iter().any(|m| m.source == module.source) {
            let problem = format!("`{}` is already listed", record.source);
            let fix = "list each module once";
            issues.push(Issue::new(format!("modules[{i}].source"), problem, fix));
            continue;
        }
        modules.push(module);
    }
    debug_assert!(modules.len() <= Limit::Modules.max());
    modules
}

fn module(
    i: usize,
    record: &record::Module,
    base: &Base,
    issues: &mut Issues,
) -> Option<ModuleEntry> {
    let at = |field: &str| format!("modules[{i}].{field}");
    let limit = Limit::ContributionsPerModule;
    let fix = "set only what the module declares";
    within(&at("settings"), record.settings.len(), limit, fix, issues);
    within(&at("hotkeys"), record.hotkeys.len(), limit, fix, issues);
    let source = match record.integrity.as_deref() {
        Some(integrity) => pinned(&record.source, integrity, at, base),
        None => source(&record.source, &at("source"), base),
    };
    let source = issues.keep(source)?;
    let permissions = record
        .permissions
        .as_ref()
        .map(|listed| listed.iter().copied().collect());
    if let ModuleSource::Remote(url) = &source
        && !is_loopback(url)
        && permissions.is_none()
    {
        issues.push(Issue::new(
            at("permissions"),
            format!("the module comes from `{url}`, whose manifest could change after it was listed"),
            "list what the module may have, such as `\"permissions\": [\"apps.launch\"]`, or `[]` for nothing",
        ));
    }
    Some(ModuleEntry {
        source,
        permissions,
        settings: record.settings.clone(),
        hotkeys: hotkeys(&record.hotkeys, &at("hotkeys"), issues),
    })
}

/// The desk's keys for the module's commands, by command id.
fn hotkeys(
    raw: &BTreeMap<String, String>,
    path: &str,
    issues: &mut Issues,
) -> BTreeMap<String, Hotkey> {
    let mut parsed = BTreeMap::new();
    for (command, key) in raw {
        // The command id as a JSON string, quoted and escaped.
        let at = format!("{path}[{}]", serde_json::Value::from(command.as_str()));
        if let Some(hotkey) = issues.keep(Hotkey::parse(key, &at)) {
            parsed.insert(command.clone(), hotkey);
        }
    }
    parsed
}

/// A package name as it is; a path or URL resolved against the manifest, as a folder.
fn source(raw: &str, path: &str, base: &Base) -> Result<ModuleSource, Issue> {
    if !is_path_or_url(raw) {
        if is_package_name(raw) {
            return Ok(ModuleSource::Package(raw.to_owned()));
        }
        return Err(Issue::new(
            path,
            format!("`{raw}` is not a package name, a relative path or a URL"),
            "use an npm package name such as `@qordia/dock`, a path that starts with `./`, or an https URL",
        ));
    }
    let mut url = base.resolve(raw, path)?;
    if url.path().to_ascii_lowercase().ends_with(".tgz") {
        let problem =
            format!("`{raw}` is a module's .tgz, which runs only pinned by its integrity");
        return Err(Issue::new(path, problem, PIN_FIX));
    }
    if !url.path().ends_with('/') {
        let folder = format!("{}/", url.path());
        url.set_path(&folder);
    }
    if url.scheme() == "file" {
        return Ok(ModuleSource::Folder(url));
    }
    Ok(ModuleSource::Remote(url))
}

/// A module pinned by `integrity` to the `.tgz` at `raw`, the path or URL of a file resolved
/// against the manifest, whatever its name ends in, as some registries' do not end in `.tgz`.
/// `at` gives the JSON path of a field of its entry.
fn pinned(
    raw: &str,
    integrity: &str,
    at: impl Fn(&str) -> String,
    base: &Base,
) -> Result<ModuleSource, Issue> {
    let Some(integrity) = Integrity::parse(integrity) else {
        let problem = "it is not a sha512 hash in base64, such as npm writes";
        return Err(Issue::new(at("integrity"), problem, PIN_FIX));
    };
    let path = at("source");
    if is_path_or_url(raw) {
        let tarball = base.resolve(raw, &path)?;
        if !tarball.path().ends_with('/') {
            return Ok(ModuleSource::Pinned { tarball, integrity });
        }
    }
    let problem = format!("`{raw}` is not the path or URL of a file, its .tgz");
    Err(Issue::new(path, problem, PIN_FIX))
}

fn is_path_or_url(raw: &str) -> bool {
    let is_path = raw.starts_with("./") || raw.starts_with("../") || raw.starts_with('/');
    is_path || Url::parse(raw).is_ok()
}

/// An npm package name, `name` or `@scope/name`: lowercase letters, digits, `-`, `.`, `_` and
/// `~`, with no part starting with `.` or `_`.
fn is_package_name(raw: &str) -> bool {
    let part = |p: &str| {
        let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._~".contains(&b);
        !p.is_empty() && !p.starts_with(['.', '_']) && p.bytes().all(allowed)
    };
    let name = match raw.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .and_then(|(scope, name)| part(scope).then_some(name)),
        None => Some(raw),
    };
    raw.len() <= PACKAGE_NAME_BYTES && name.is_some_and(part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::location::testing::{base, local};

    #[test]
    fn sources_are_packages_folders_or_urls() {
        let package = |raw: &str| ModuleSource::Package(raw.to_owned());
        assert_eq!(
            source("@qordia/dock", "p", &local()),
            Ok(package("@qordia/dock"))
        );
        assert_eq!(source("audit-log", "p", &local()), Ok(package("audit-log")));
        let folder = Url::parse("file:///C:/desk/modules/audit/").unwrap();
        for raw in ["./modules/audit", "./modules/audit/"] {
            assert_eq!(
                source(raw, "p", &local()),
                Ok(ModuleSource::Folder(folder.clone()))
            );
        }
        let remote = Url::parse("https://modules.acme.example/audit/").unwrap();
        let at = "https://modules.acme.example/audit";
        assert_eq!(
            source(at, "p", &local()),
            Ok(ModuleSource::Remote(remote.clone()))
        );
        let desk = base("https://modules.acme.example/qordia.json");
        assert_eq!(
            source("./audit", "p", &desk),
            Ok(ModuleSource::Remote(remote))
        );
    }

    #[test]
    fn bad_sources_name_the_fix() {
        for raw in [
            "Dock",
            "@qordia",
            "@/dock",
            ".dock",
            "_dock",
            "a b",
            "modules\\audit",
        ] {
            let issue = source(raw, "modules[0].source", &local()).unwrap_err();
            assert_eq!(issue.path, "modules[0].source");
            assert!(
                issue
                    .problem
                    .ends_with("is not a package name, a relative path or a URL")
            );
        }
        let outside = source("../elsewhere", "p", &local()).unwrap_err();
        assert!(
            outside
                .problem
                .ends_with("is outside the manifest's folder"),
            "{outside}"
        );
        assert!(source("http://modules.acme.example/x", "p", &local()).is_err());
        let long = "a".repeat(PACKAGE_NAME_BYTES);
        assert!(is_package_name(&long));
        assert!(!is_package_name(&format!("{long}a")));
    }

    #[test]
    fn a_tgz_runs_only_pinned_by_its_integrity() {
        let integrity = format!("sha512-{}==", "A".repeat(86));
        let at = |field: &str| format!("modules[0].{field}");
        let desk = base("https://desks.acme.example/fx/qordia.json");
        let pin = |raw: &str, integrity: &str| pinned(raw, integrity, at, &desk);
        let tarball = "https://registry.acme.example/acme-audit/-/acme-audit-1.2.0.tgz";
        let Ok(ModuleSource::Pinned { tarball: url, .. }) = pin(tarball, &integrity) else {
            panic!("not pinned");
        };
        assert_eq!(url.as_str(), tarball);
        for raw in [
            "./modules/acme-audit-1.2.0.tgz",
            "https://npm.pkg.github.com/download/@acme/audit/1.2.0/0123abcd",
        ] {
            let pinned = pin(raw, &integrity);
            assert!(matches!(pinned, Ok(ModuleSource::Pinned { .. })), "{raw}");
        }

        for raw in [
            "@acme/audit",
            "./modules/audit/",
            "https://registry.acme.example/",
        ] {
            let issue = pin(raw, &integrity).unwrap_err();
            assert_eq!(issue.path, "modules[0].source", "{raw}");
            assert!(
                issue
                    .problem
                    .ends_with("is not the path or URL of a file, its .tgz"),
                "{issue}"
            );
        }
        let issue = pin(tarball, "sha512-A").unwrap_err();
        assert_eq!(issue.path, "modules[0].integrity");
        let issue = source(tarball, "modules[0].source", &desk).unwrap_err();
        assert!(
            issue.problem.ends_with("runs only pinned by its integrity"),
            "{issue}"
        );
    }
}
