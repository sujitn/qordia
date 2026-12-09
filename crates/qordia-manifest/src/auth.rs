//! The desk's sign-in, and the scopes each app may have tokens for.

use core::time::Duration;
use std::collections::{BTreeMap, BTreeSet};

use qordia_core::{Limit, Scope};
use qordia_types::manifest_v1 as record;
use url::Url;

use crate::check::{is_lowercase_name, key_path, not_blank, short_name, within};
use crate::error::{Issue, Issues};
use crate::location::check_network;
use crate::model::{Auth, Roles};

/// The redirect address of a desk that names none.
const REDIRECT: &str = "http://localhost/callback";

/// The claim that grants roles when the manifest names none.
const CLAIM: &str = "groups";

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
    let roles = record.roles.as_ref().map(|it| check_roles(it, issues));
    Some(Auth {
        scopes,
        issuer: provider?,
        client_id: record.client_id.clone(),
        redirect: redirect?,
        idle,
        longest,
        offline: None,
        roles,
    })
}

/// The roles `record` grants. The provider's values are matched exactly, as they are written.
fn check_roles(record: &record::Roles, issues: &mut Issues) -> Roles {
    let claim = record.claim.as_deref().unwrap_or(CLAIM);
    let fix = "use the claim's name as the provider spells it, such as `groups` or `roles`";
    short_name(claim, "auth.roles.claim", fix, issues);
    let fix = format!("grant at most {} roles", Limit::Roles.max());
    let (path, count) = ("auth.roles.grants", record.grants.len());
    let mut grants = BTreeMap::new();
    if within(path, count, Limit::Roles, &fix, issues) {
        for (role, values) in &record.grants {
            let path = key_path(path, role);
            grants.insert(role.clone(), grant(role, values, &path, issues));
        }
    }
    Roles {
        claim: claim.to_owned(),
        grants,
    }
}

/// The values at `path` that grant `role`.
fn grant(role: &str, values: &[String], path: &str, issues: &mut Issues) -> BTreeSet<String> {
    if !is_lowercase_name(role, b"-") || Limit::IdLength.check(role.len()).is_err() {
        let problem = format!("`{role}` is not a role's name");
        let fix = "use lowercase letters, digits and hyphens, such as `risk-manager`";
        issues.push(Issue::new(path, problem, fix));
    }
    let most = Limit::ValuesPerRole.max();
    let fix = format!("list at most {most} values for one role");
    if !within(path, values.len(), Limit::ValuesPerRole, &fix, issues) {
        return BTreeSet::new();
    }
    if values.is_empty() {
        let fix = "list the values of the claim that grant it, such as group ids";
        issues.push(Issue::new(path, "it grants the role to nobody", fix));
    }
    for (i, value) in values.iter().enumerate() {
        let fix = "use a value of the claim, such as a group's id";
        short_name(value, &format!("{path}[{i}]"), fix, issues);
    }
    values.iter().cloned().collect()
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
    fn roles_come_from_the_groups_claim_unless_the_desk_names_another() {
        let grants = json!({ "trader": ["0760b6cf", "Traders"], "risk-manager": ["Risk"] });
        let with = |roles: Value| json!({ "issuer": ISSUER, "clientId": "desk", "roles": roles });
        let roles = |auth: &Value| {
            desk(auth, &["openid"])
                .unwrap()
                .auth()
                .unwrap()
                .roles
                .clone()
        };
        let groups = roles(&with(json!({ "grants": grants }))).unwrap();
        assert_eq!(groups.claim, "groups");
        let trader = BTreeSet::from(["0760b6cf".to_owned(), "Traders".to_owned()]);
        assert_eq!(groups.grants["trader"], trader);
        let named = roles(&with(json!({ "claim": "roles", "grants": grants }))).unwrap();
        assert_eq!(
            (named.claim.as_str(), named.grants),
            ("roles", groups.grants)
        );
        let none = json!({ "issuer": ISSUER, "clientId": "desk" });
        assert_eq!(roles(&none), None);
    }

    #[test]
    fn a_role_has_a_plain_name_and_values_that_grant_it() {
        let grants = json!({ "Trader": ["x"], "ops": [], "risk": ["", "y", "Traders "] });
        let roles = json!({ "claim": " ", "grants": grants });
        let auth = json!({ "issuer": ISSUER, "clientId": "desk", "roles": roles });
        let wrong = [
            "auth.roles.claim",
            r#"auth.roles.grants["Trader"]"#,
            r#"auth.roles.grants["ops"]"#,
            r#"auth.roles.grants["risk"][0]"#,
            r#"auth.roles.grants["risk"][2]"#,
        ];
        assert_eq!(problems(&auth, &["openid"]), wrong);
    }

    #[test]
    fn roles_and_the_values_that_grant_one_are_capped() {
        let grants = |roles: usize, values: usize| {
            let values: Vec<String> = (0..values).map(|i| i.to_string()).collect();
            let grants = (0..roles).map(|i| (format!("role-{i}"), json!(values)));
            let roles = json!({ "grants": grants.collect::<serde_json::Map<_, _>>() });
            json!({ "issuer": ISSUER, "clientId": "desk", "roles": roles })
        };
        let (roles, values) = (Limit::Roles.max(), Limit::ValuesPerRole.max());
        assert!(desk(&grants(roles, values), &["openid"]).is_ok());
        assert_eq!(
            problems(&grants(roles + 1, 1), &["openid"]),
            ["auth.roles.grants"]
        );
        let wrong = [r#"auth.roles.grants["role-0"]"#];
        assert_eq!(problems(&grants(1, values + 1), &["openid"]), wrong);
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
