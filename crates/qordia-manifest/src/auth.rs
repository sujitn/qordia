//! The desk's sign-in, and the scopes each app may have tokens for.

use core::time::Duration;
use std::collections::BTreeSet;

use qordia_core::{Limit, Scope};
use qordia_types::manifest_v1 as record;
use url::Url;

use crate::check::{not_blank, within};
use crate::error::{Issue, Issues};
use crate::location::check_network;
use crate::model::Auth;

/// The redirect address of a desk that names none.
const REDIRECT: &str = "http://localhost/callback";

const SCOPE_FIX: &str = "use the scope's name at the provider, such as `api://trades/read`";

/// The scopes the desk's apps may use: those it lists, and `openid` on any desk that signs in.
pub(crate) fn desk_scopes(record: Option<&record::Auth>, issues: &mut Issues) -> BTreeSet<Scope> {
    let Some(record) = record else {
        return BTreeSet::new();
    };
    let mut scopes = scopes(&record.scopes, "auth.scopes", issues);
    scopes.extend(Scope::parse("openid"));
    scopes
}

/// The desk's checked `auth` section, with the scopes [`desk_scopes`] found.
pub(crate) fn check(
    record: &record::Auth,
    scopes: BTreeSet<Scope>,
    issues: &mut Issues,
) -> Option<Auth> {
    let provider = issues.keep(issuer(&record.issuer));
    let fix = "use the client id the provider gave the desk";
    not_blank(&record.client_id, "auth.clientId".to_owned(), fix, issues);
    let redirect = record.redirect_uri.as_deref().unwrap_or(REDIRECT);
    let redirect = issues.keep(redirect_address(redirect));
    let session = record.session.clone().unwrap_or_default();
    let idle = minutes(session.idle_minutes, "auth.session.idleMinutes", issues);
    let longest = minutes(session.max_minutes, "auth.session.maxMinutes", issues);
    Some(Auth {
        scopes,
        issuer: provider?,
        client_id: record.client_id.clone(),
        redirect: redirect?,
        idle,
        longest,
        offline: None,
    })
}

/// The scopes `listed` at `path`, all of them the desk's.
pub(crate) fn within_desk(
    listed: &[String],
    path: &str,
    desk: &BTreeSet<Scope>,
    issues: &mut Issues,
) -> BTreeSet<Scope> {
    let scopes = scopes(listed, path, issues);
    for scope in scopes.difference(desk) {
        let problem = format!("`{scope}` is not one of the desk's scopes");
        let fix = "add it to the desk's `auth.scopes`, or remove it here";
        issues.push(Issue::new(path, problem, fix));
    }
    scopes
}

fn scopes(listed: &[String], path: &str, issues: &mut Issues) -> BTreeSet<Scope> {
    let fix = format!("list at most {} scopes", Limit::Scopes.max());
    if !within(path, listed.len(), Limit::Scopes, &fix, issues) {
        return BTreeSet::new();
    }
    let parse = |(i, raw): (usize, &String)| {
        let scope = Scope::parse(raw);
        issues.keep(scope.map_err(|e| Issue::new(format!("{path}[{i}]"), e.to_string(), SCOPE_FIX)))
    };
    listed.iter().enumerate().filter_map(parse).collect()
}

/// The issuer stays as written, because the provider's documents must match it exactly.
fn issuer(raw: &str) -> Result<String, Issue> {
    let fix = "use the provider's https issuer URL, such as `https://login.acme.example`";
    service(raw, "auth.issuer", fix).map(|_| raw.to_owned())
}

/// The URL `raw` at `path`, which a service's own paths go after.
pub(crate) fn service(raw: &str, path: &str, fix: &str) -> Result<Url, Issue> {
    let issue = |problem: String| Issue::new(path, problem, fix);
    let url = Url::parse(raw).map_err(|e| issue(format!("`{raw}` is not a valid URL: {e}")))?;
    check_network(&url).map_err(|refusal| issue(refusal.to_string()))?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err(issue(format!("`{raw}` has a query or a fragment")));
    }
    Ok(url)
}

fn redirect_address(raw: &str) -> Result<Url, Issue> {
    let url = Url::parse(raw).ok().filter(|url| {
        // The provider compares it as written, so it must be written as it will be sent.
        let ours = raw == "qordia://auth" || url.scheme() == "http" && check_network(url).is_ok();
        let plain = url.username().is_empty() && url.password().is_none();
        ours && plain && url.fragment().is_none() && url.as_str() == raw
    });
    url.ok_or_else(|| {
        Issue::new(
            "auth.redirectUri",
            format!("`{raw}` does not lead back to the desk"),
            "use http on localhost, such as `http://localhost/callback`, or `qordia://auth`",
        )
    })
}

fn minutes(value: Option<i64>, path: &str, issues: &mut Issues) -> Option<Duration> {
    let minutes = value?;
    let seconds = u64::try_from(minutes).ok().and_then(|m| m.checked_mul(60));
    let seconds = seconds.filter(|seconds| *seconds > 0).ok_or_else(|| {
        let problem = format!("{minutes} is not a number of minutes to wait");
        Issue::new(path, problem, "use 1 or more, or remove it for no limit")
    });
    issues.keep(seconds).map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Manifest;
    use serde_json::{Value, json};

    /// A desk with `auth`, and an app with the scopes `app`.
    fn desk(auth: &Value, app: &[&str]) -> Result<Manifest, Vec<Issue>> {
        let app = json!({
            "appId": "blotter", "title": "Blotter", "type": "web",
            "details": { "url": "blotter/index.html" }, "auth": { "scopes": app },
        });
        let platform = json!({ "id": "acme", "name": "Acme" });
        let manifest = json!({ "platform": platform, "apps": [app], "auth": auth }).to_string();
        let location = Url::parse("file:///desk/qordia.json").unwrap();
        let parsed = crate::parse(manifest.as_bytes(), &location);
        parsed.map_err(|error| error.issues().to_vec())
    }

    /// Where the problems of a desk with `auth` are.
    fn problems(auth: &Value, app: &[&str]) -> Vec<String> {
        let issues = desk(auth, app).unwrap_err().into_iter();
        issues.map(|issue| issue.path).collect()
    }

    const ISSUER: &str = "https://login.acme.example/";

    #[test]
    fn a_desk_that_signs_in_gets_defaults() {
        let auth = json!({ "issuer": ISSUER, "clientId": "desk", "scopes": ["trades"] });
        let desk = desk(&auth, &["trades", "openid"]).unwrap();
        let auth = desk.auth().unwrap();
        // Spelled as the provider spells it, slash included.
        assert_eq!(auth.issuer, ISSUER);
        assert_eq!(auth.redirect.as_str(), REDIRECT);
        assert_eq!((auth.idle, auth.longest), (None, None));
        let scopes: Vec<&str> = desk.apps()[0].scopes.iter().map(Scope::as_str).collect();
        assert_eq!(scopes, ["openid", "trades"]);
    }

    #[test]
    fn a_session_policy_is_in_minutes() {
        let auth = json!({
            "issuer": ISSUER, "clientId": "desk", "redirectUri": "qordia://auth",
            "session": { "idleMinutes": 15, "maxMinutes": 600 },
        });
        let desk = desk(&auth, &[]).unwrap();
        let auth = desk.auth().unwrap();
        assert_eq!(auth.redirect.as_str(), "qordia://auth");
        assert_eq!(auth.idle, Some(Duration::from_mins(15)));
        assert_eq!(auth.longest, Some(Duration::from_mins(600)));
    }

    #[test]
    fn every_problem_is_reported_once() {
        let auth = json!({
            "issuer": "http://login.acme.example", "clientId": " ", "scopes": ["a b", "trades"],
            "redirectUri": "https://acme.example/", "session": { "idleMinutes": 0, "maxMinutes": -1 },
        });
        let expected = [
            "auth.scopes[0]",
            "auth.issuer",
            "auth.clientId",
            "auth.redirectUri",
            "auth.session.idleMinutes",
            "auth.session.maxMinutes",
        ];
        assert_eq!(problems(&auth, &["trades"]), expected);
        for redirect in [
            "http://localhost",
            "http://localhost:80/callback",
            "http://localhost/callback#desk",
            "http://alice@localhost/callback",
            "http://:secret@localhost/callback",
        ] {
            let auth = json!({ "issuer": ISSUER, "clientId": "desk", "redirectUri": redirect });
            assert_eq!(problems(&auth, &[]), ["auth.redirectUri"]);
        }
        for issuer in ["login", "https://login.acme.example/?tenant=x"] {
            let auth = json!({ "issuer": issuer, "clientId": "desk" });
            assert_eq!(problems(&auth, &[]), ["auth.issuer"]);
        }
    }

    #[test]
    fn an_app_has_only_scopes_of_the_desk() {
        let no_sign_in = desk(&Value::Null, &["openid"]);
        assert_eq!(no_sign_in.unwrap_err()[0].path, "apps[0].auth.scopes");
        let auth = json!({ "issuer": ISSUER, "clientId": "desk" });
        let issues = desk(&auth, &["trades"]).unwrap_err();
        assert_eq!(issues[0].path, "apps[0].auth.scopes");
        assert_eq!(
            issues[0].problem,
            "`trades` is not one of the desk's scopes"
        );
    }

    #[test]
    fn the_scope_count_is_capped_at_the_boundary() {
        let max = Limit::Scopes.max();
        let auth = |count: usize| {
            let scopes: Vec<String> = (0..count).map(|n| format!("s{n}")).collect();
            json!({ "issuer": ISSUER, "clientId": "desk", "scopes": scopes })
        };
        let full = desk(&auth(max), &[]).unwrap();
        // And `openid`.
        assert_eq!(full.auth().unwrap().scopes.len(), max + 1);
        assert_eq!(problems(&auth(max + 1), &[]), ["auth.scopes"]);
    }
}
