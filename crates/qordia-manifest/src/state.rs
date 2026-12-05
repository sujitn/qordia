//! How the desk keeps layouts and app state.

use core::time::Duration;
use std::collections::BTreeSet;

use qordia_core::Scope;
use qordia_types::manifest_v1::{self as record, LocalMode};
use qordia_workspace::Key;

use crate::auth::{service, within_desk};
use crate::error::{Issue, Issues};
use crate::model::{RemoteState, State};

const AUTOSAVE: Duration = Duration::from_secs(30);
const SHORTEST_AUTOSAVE: Duration = Duration::from_secs(5);

/// The checked `state` section of `manifest`, with its scopes among `desk`, the desk's.
pub(crate) fn check(
    manifest: &record::PlatformManifest,
    desk: &BTreeSet<Scope>,
    issues: &mut Issues,
) -> State {
    let state = manifest.state.clone().unwrap_or_default();
    let local = state.local.unwrap_or_default();
    let remote = state.remote.as_ref();
    let workspace = state.defaults.and_then(|defaults| defaults.workspace);
    State {
        autosave: local
            .autosave_seconds
            .and_then(|seconds| issues.keep(autosave(seconds)))
            .unwrap_or(AUTOSAVE),
        local: local.mode.unwrap_or(LocalMode::Cache),
        remote: remote.and_then(|remote| check_remote(remote, &manifest.apps, desk, issues)),
        workspace: workspace.and_then(|name| issues.keep(team_workspace(&name))),
    }
}

fn autosave(seconds: i64) -> Result<Duration, Issue> {
    let every = u64::try_from(seconds).map(Duration::from_secs).ok();
    every
        .filter(|every| *every >= SHORTEST_AUTOSAVE)
        .ok_or_else(|| {
            let problem = format!("{seconds} seconds is too short");
            Issue::new("state.local.autosaveSeconds", problem, "use 5 or more")
        })
}

fn team_workspace(name: &str) -> Result<Key, Issue> {
    Key::parse(name).map_err(|error| {
        let fix = "use the name the team's workspace is saved under";
        Issue::new("state.defaults.workspace", error.to_string(), fix)
    })
}

fn check_remote(
    record: &record::RemoteState,
    apps: &[record::App],
    desk: &BTreeSet<Scope>,
    issues: &mut Issues,
) -> Option<RemoteState> {
    let fix = "use the service's https URL, such as `https://state.acme.example`";
    let url = issues.keep(service(&record.url, "state.remote.url", fix));
    let path = "state.remote.scopes";
    let scopes = within_desk(&record.scopes, path, desk, issues);
    if record.scopes.is_empty() {
        let fix = "list a scope that gives an access token for the service";
        issues.push(Issue::new(path, "it is empty", fix));
    }
    for (i, app) in apps.iter().enumerate() {
        let theirs = app.auth.iter().flat_map(|auth| &auth.scopes);
        for scope in theirs.filter(|scope| record.scopes.contains(scope)) {
            // With it, the app could read what every other app keeps there.
            let problem = format!("`{scope}` is for the state service");
            let fix = "remove it, as no app may use the state service itself";
            issues.push(Issue::new(format!("apps[{i}].auth.scopes"), problem, fix));
        }
    }
    Some(RemoteState {
        url: url?,
        scopes,
        live: record.live.unwrap_or(true),
    })
}

#[cfg(test)]
mod tests {
    use qordia_core::Limit;
    use serde_json::{Value, json};
    use url::Url;

    use super::*;
    use crate::model::Manifest;

    /// A desk with `state` that signs in, with an app that has the scope `trades`.
    fn desk(state: &Value) -> Result<Manifest, Vec<String>> {
        let manifest = json!({
            "platform": { "id": "acme", "name": "Acme" },
            "apps": [{
                "appId": "blotter", "title": "Blotter", "type": "web",
                "details": { "url": "blotter/index.html" }, "auth": { "scopes": ["trades"] },
            }],
            "auth": {
                "issuer": "https://login.acme.example", "clientId": "desk",
                "scopes": ["state", "trades"],
            },
            "state": state,
        });
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let parsed = crate::parse(manifest.to_string().as_bytes(), &location);
        parsed.map_err(|error| {
            let issues = error.issues().iter();
            issues.map(|issue| issue.path.clone()).collect()
        })
    }

    #[test]
    fn a_desk_keeps_its_windows_without_being_told() {
        let state = desk(&json!({})).unwrap().state().clone();
        assert_eq!(state.autosave, Duration::from_secs(30));
        assert_eq!(state.local, LocalMode::Cache);
        assert_eq!((state.remote, state.workspace), (None, None));
    }

    #[test]
    fn a_desk_may_keep_nothing_on_disk() {
        let local = json!({ "local": { "mode": "memory" } });
        assert_eq!(desk(&local).unwrap().state().local, LocalMode::Memory);
        assert!(desk(&json!({ "local": { "mode": "disk" } })).is_err());
    }

    #[test]
    fn a_desk_may_have_a_state_service() {
        let remote = json!({ "url": "https://state.acme.example/v", "scopes": ["state"] });
        let desk = desk(&json!({ "remote": remote, "local": { "autosaveSeconds": 5 } })).unwrap();
        let state = desk.state();
        assert_eq!(state.autosave, SHORTEST_AUTOSAVE);
        let remote = state.remote.as_ref().unwrap();
        assert_eq!(remote.url.as_str(), "https://state.acme.example/v");
        assert!(remote.live);
        let scopes: Vec<&str> = remote.scopes.iter().map(Scope::as_str).collect();
        assert_eq!(scopes, ["state"]);
    }

    #[test]
    fn every_problem_is_reported() {
        let long = "a".repeat(Limit::DocumentKeyBytes.max() + 1);
        let problems = desk(&json!({
            "local": { "autosaveSeconds": 4 },
            "remote": { "url": "http://state.acme.example", "scopes": ["trades", "other"] },
            "defaults": { "workspace": long },
        }));
        let expected = [
            "state.local.autosaveSeconds",
            "state.remote.url",
            "state.remote.scopes",
            "apps[0].auth.scopes",
            "state.defaults.workspace",
        ];
        assert_eq!(problems.unwrap_err(), expected);
        let remote = json!({ "url": "https://state.acme.example?a=b", "scopes": [] });
        let problems = desk(&json!({ "remote": remote })).unwrap_err();
        assert_eq!(problems, ["state.remote.url", "state.remote.scopes"]);
    }
}
