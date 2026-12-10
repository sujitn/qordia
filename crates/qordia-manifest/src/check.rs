//! Stage 2: the generated record to the checked [`Manifest`]. Every check runs, so one pass
//! reports every issue (up to `Limit::ManifestIssues`), each with its JSON path and a fix.

use std::collections::BTreeSet;

use qordia_core::{AppId, Limit};
use qordia_types::manifest_v1 as record;
use qordia_workspace::PlatformId;

use crate::error::{Issue, Issues, ManifestError};
use crate::location::Base;
use crate::model::{Manifest, Platform, Source, Workspace, WorkspaceId};
use crate::{apps, auth, modules, state};

pub(crate) const SPLIT: &str = "split the desk into several manifests";

/// Checks `manifest`, which was parsed from `source`, loaded from `base`.
pub(crate) fn check(
    manifest: &record::PlatformManifest,
    base: &Base,
    source: &[u8],
) -> Result<Manifest, ManifestError> {
    let mut issues = Issues::default();
    let platform = platform(&manifest.platform, base, &mut issues);
    let scopes = auth::desk_scopes(manifest.auth.as_ref(), &mut issues);
    let apps = apps::apps(&manifest.apps, &scopes, base, &mut issues);
    let state = state::check(manifest, &scopes, &mut issues);
    let auth = manifest.auth.as_ref();
    let auth = auth.and_then(|record| auth::check(record, scopes, &mut issues));
    let known: BTreeSet<&str> = manifest.apps.iter().map(|a| a.app_id.as_str()).collect();
    let workspaces = workspaces(&manifest.workspaces, &known, &mut issues);
    // When the list itself was rejected, the start workspace cannot be checked against it.
    let start = manifest.platform.start_workspace.as_deref();
    let start_workspace = workspaces
        .as_deref()
        .zip(start)
        .and_then(|(listed, id)| start_workspace(id, listed, &mut issues));
    let workspaces = workspaces.unwrap_or_default();
    let modules = modules::modules(manifest.modules.as_ref(), base, &mut issues);
    let desk_id = desk_id(base, &manifest.platform.id, &mut issues);
    issues.finish(platform.map(|platform| Manifest {
        location: base.url().clone(),
        source: Source(source.to_vec()),
        desk_id,
        platform,
        apps,
        workspaces,
        start_workspace,
        auth,
        state,
        modules,
    }))
}

/// Whether `count` is within `limit`; reports an issue at `path` when it is not.
pub fn within(path: &str, count: usize, limit: Limit, fix: &str, issues: &mut Issues) -> bool {
    let checked = limit
        .check(count)
        .map_err(|error| Issue::new(path, error.to_string(), fix));
    issues.keep(checked).is_some()
}

/// Whether `text` has more than white space; reports an issue at `path` when it does not.
pub fn not_blank(text: &str, path: String, fix: &str, issues: &mut Issues) -> bool {
    let blank = text.trim().is_empty();
    if blank {
        issues.push(Issue::new(path, "it is empty", fix));
    }
    !blank
}

/// The JSON path of the entry `key` of the map at `path`, with the key quoted and escaped as a
/// JSON string, such as `apps[0].hotkeys["save"]`.
#[must_use]
pub fn key_path(path: &str, key: &str) -> String {
    format!("{path}[{}]", serde_json::Value::from(key))
}

/// Reports an issue at `path` when `name`, such as an FDC3 intent name or context type, or a value
/// a provider sends, is not one that could be sent: blank, padded with spaces, or longer than
/// `Limit::IdLength` bytes.
pub fn short_name(name: &str, path: &str, fix: &str, issues: &mut Issues) {
    if !not_blank(name, path.to_owned(), fix, issues) {
        return;
    }
    if name.trim() != name {
        let problem = format!("`{name}` has spaces at either end");
        issues.push(Issue::new(path, problem, fix));
        return;
    }
    let fix = format!("shorten it to {} bytes or fewer", Limit::IdLength.max());
    within(path, name.len(), Limit::IdLength, &fix, issues);
}

/// The desk id names the desk's data folder and lock, so its length is capped as a whole.
fn desk_id(base: &Base, platform_id: &str, issues: &mut Issues) -> String {
    let desk_id = base.desk_id(platform_id);
    if let Err(error) = Limit::DeskIdLength.check(desk_id.len()) {
        issues.push(Issue::new(
            "platform.id",
            format!("the desk id `{desk_id}` is too long: {error}"),
            "use a shorter `platform.id`, or serve the manifest from a shorter host name",
        ));
    }
    desk_id
}

/// Whether `text` is lowercase letters and digits, with the bytes of `inner` allowed inside
/// but not at either end.
#[must_use]
pub fn is_lowercase_name(text: &str, inner: &[u8]) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let edge = |b: Option<u8>| b.is_some_and(plain);
    edge(text.bytes().next())
        && edge(text.bytes().next_back())
        && text.bytes().all(|b| plain(b) || inner.contains(&b))
}

/// Lowercase letters, digits and hyphens, starting and ending with a letter or digit: safe
/// as a segment of the runtime's app identifier. The length is capped on the whole desk id.
fn is_platform_id(id: &str) -> bool {
    is_lowercase_name(id, b"-")
}

fn platform(record: &record::Platform, base: &Base, issues: &mut Issues) -> Option<Platform> {
    let id = PlatformId::parse(&record.id).ok();
    let id = id.filter(|id| is_platform_id(id.as_str()));
    if id.is_none() {
        issues.push(Issue::new(
            "platform.id",
            format!("`{}` is not a valid desk id", record.id),
            "use lowercase letters, digits and hyphens, starting and ending with a letter or digit, such as `acme-trading`",
        ));
    }
    let fix = "give the desk a display name, such as `Acme Trading`";
    not_blank(&record.name, "platform.name".to_owned(), fix, issues);
    let icon = record
        .icon
        .as_deref()
        .and_then(|raw| issues.keep(base.resolve(raw, "platform.icon")));
    Some(Platform {
        id: id?,
        name: record.name.clone(),
        icon,
    })
}

/// The workspaces that pass every check, or `None` when there are too many to check.
fn workspaces(
    records: &[record::Workspace],
    known: &BTreeSet<&str>,
    issues: &mut Issues,
) -> Option<Vec<Workspace>> {
    let count = records.len();
    if !within("workspaces", count, Limit::Workspaces, SPLIT, issues) {
        return None;
    }
    let mut workspaces: Vec<Workspace> = Vec::with_capacity(count);
    for (i, record) in records.iter().enumerate() {
        let Some(workspace) = workspace(i, record, known, issues) else {
            continue;
        };
        if workspaces.iter().any(|w| w.id == workspace.id) {
            let problem = format!("`{}` is already the id of another workspace", workspace.id);
            let fix = "give every workspace a unique id";
            issues.push(Issue::new(format!("workspaces[{i}].id"), problem, fix));
            continue;
        }
        workspaces.push(workspace);
    }
    Some(workspaces)
}

fn workspace(
    i: usize,
    record: &record::Workspace,
    known: &BTreeSet<&str>,
    issues: &mut Issues,
) -> Option<Workspace> {
    let at = |field: &str| format!("workspaces[{i}].{field}");
    let id = WorkspaceId::parse(&record.id).map_err(|e| {
        let fix = "use visible ASCII characters only, with no spaces, such as `trading`";
        Issue::new(at("id"), e.to_string(), fix)
    });
    let id = issues.keep(id);
    not_blank(
        &record.title,
        at("title"),
        "give the workspace a display title",
        issues,
    );
    let fix = "open fewer apps in one workspace";
    if !within(&at("apps"), record.apps.len(), Limit::Windows, fix, issues) {
        return None;
    }
    let mut apps = Vec::with_capacity(record.apps.len());
    for (j, entry) in record.apps.iter().enumerate() {
        if !known.contains(entry.app_id.as_str()) {
            let problem = format!("`{}` is not the appId of any app in `apps`", entry.app_id);
            let fix = "use the appId of an app in this manifest";
            issues.push(Issue::new(at(&format!("apps[{j}].appId")), problem, fix));
        }
        // An app id that fails to parse is reported once, at the app itself.
        apps.extend(AppId::parse(&entry.app_id).ok());
    }
    Some(Workspace {
        id: id?,
        title: record.title.clone(),
        apps,
    })
}

fn start_workspace(
    raw: &str,
    workspaces: &[Workspace],
    issues: &mut Issues,
) -> Option<WorkspaceId> {
    let found = workspaces.iter().find(|w| w.id.as_str() == raw);
    if found.is_none() {
        issues.push(Issue::new(
            "platform.startWorkspace",
            format!("`{raw}` is not the id of any workspace in `workspaces`"),
            "use the id of a workspace in this manifest, or remove `startWorkspace`",
        ));
    }
    found.map(|w| w.id.clone())
}
