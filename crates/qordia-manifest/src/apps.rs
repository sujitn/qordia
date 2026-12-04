//! Checks for each app record: its id and key, title, location, window size, listing and
//! intents.

use std::collections::BTreeSet;

use qordia_core::{AppId, AppKey, Limit, Scope};
use qordia_types::manifest_v1 as record;
use qordia_windows::Size;

use crate::check::{SPLIT, not_blank, within};
use crate::error::{Issue, Issues};
use crate::location::{self, Base};
use crate::model::App;
use crate::{auth, intents, listing};

const ID_FIX: &str =
    "use visible ASCII characters only, with no spaces, such as `com.acme.blotter`";

fn key_fix() -> String {
    let max = Limit::AppKeyLength.max();
    format!(
        "start and end the appId with a letter or digit, and keep it to {max} characters or fewer"
    )
}

/// The apps that pass every check, in manifest order. Ids and keys are unique, and their scopes
/// are among `scopes`, the desk's.
pub(crate) fn apps(
    records: &[record::App],
    scopes: &BTreeSet<Scope>,
    base: &Base,
    issues: &mut Issues,
) -> Vec<App> {
    if !within("apps", records.len(), Limit::Apps, SPLIT, issues) {
        return Vec::new();
    }
    let mut apps: Vec<App> = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
        let Some(app) = app(i, record, scopes, base, issues) else {
            continue;
        };
        if let Some(clash) = clash(&apps, &app, i) {
            issues.push(clash);
            continue;
        }
        apps.push(app);
    }
    debug_assert!(apps.len() <= Limit::Apps.max());
    apps
}

/// Every check on one record runs, so one pass reports all of its issues.
fn app(
    i: usize,
    record: &record::App,
    scopes: &BTreeSet<Scope>,
    base: &Base,
    issues: &mut Issues,
) -> Option<App> {
    let at = |field: &str| format!("apps[{i}].{field}");
    let id =
        AppId::parse(&record.app_id).map_err(|e| Issue::new(at("appId"), e.to_string(), ID_FIX));
    let id = issues.keep(id);
    let key = id.as_ref().and_then(|id| {
        let key = AppKey::of(id).map_err(|e| Issue::new(at("appId"), e.to_string(), key_fix()));
        issues.keep(key)
    });
    not_blank(
        &record.title,
        at("title"),
        "give the app a display title",
        issues,
    );
    if let Some(range) = record.fdc3_version.as_ref().filter(|r| !is_fdc3_range(r)) {
        let problem = format!("`{range}` is not a range of FDC3 versions");
        let fix = "give each version as two numbers, such as `3.0`, `^2.2` or `>=2.2 <4.0`";
        issues.push(Issue::new(at("fdc3Version"), problem, fix));
    }
    let source = issues.keep(base.resolve(&record.details.url, &at("details.url")));
    let window = record.window.clone().unwrap_or_default();
    let size = issues.keep(size(&window, &at("window")));
    let listing = listing::check(record, &at, base, issues);
    let intents = intents::check(record, &at("interop.intents.listensFor"), issues);
    let scopes = auth::app_scopes(record, &at("auth.scopes"), scopes, issues);
    Some(App {
        id: id?,
        key: key?,
        title: record.title.clone(),
        source: location::app_source(source?),
        size: size?,
        resizable: window.resizable.unwrap_or(true),
        permissions: record.permissions.iter().copied().collect(),
        scopes,
        listing,
        intents,
        record: record.clone(),
    })
}

/// Whether `range` is a range of FDC3 versions, each with two numbers, such as `^2.2`.
fn is_fdc3_range(range: &str) -> bool {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let is_version = |version: &str| {
        let parts = version.split_once('.');
        parts.is_some_and(|(major, minor)| is_number(major) && is_number(minor))
    };
    let versions = range.split([' ', '\t', '<', '>', '=', '~', '^', '|', '-']);
    let mut versions = versions.filter(|part| !part.is_empty()).peekable();
    versions.peek().is_some() && versions.all(is_version)
}

fn size(window: &record::WindowOptions, path: &str) -> Result<Size, Issue> {
    let width = window.width.unwrap_or(i64::from(Size::DEFAULT.width()));
    let height = window.height.unwrap_or(i64::from(Size::DEFAULT.height()));
    Size::new(width, height).map_err(|error| {
        Issue::new(
            path,
            error.to_string(),
            "change the width or height to fit that range",
        )
    })
}

/// An issue when `app` repeats the id or the key of an app already accepted.
fn clash(apps: &[App], app: &App, i: usize) -> Option<Issue> {
    let path = format!("apps[{i}].appId");
    if apps.iter().any(|other| other.id == app.id) {
        let problem = format!("`{}` is already the appId of another app", app.id);
        return Some(Issue::new(path, problem, "give every app a unique appId"));
    }
    let other = apps.iter().find(|other| other.key == app.key)?;
    let problem = format!(
        "`{}` and `{}` differ only in letter case or punctuation, so their windows and storage would clash",
        app.id, other.id
    );
    Some(Issue::new(path, problem, "rename one of the two apps"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AppSource;
    use url::Url;

    fn record(app_id: &str, url: &str) -> record::App {
        let json = format!(
            r#"{{"appId": "{app_id}", "title": "T", "type": "web", "details": {{"url": "{url}"}}}}"#
        );
        serde_json::from_str(&json).unwrap()
    }

    fn base() -> Base {
        Base::new(&Url::parse("file:///desk/qordia.json").unwrap()).unwrap()
    }

    fn check(records: &[record::App]) -> (Vec<App>, Vec<Issue>) {
        let mut issues = Issues::default();
        let apps = apps(records, &BTreeSet::new(), &base(), &mut issues);
        let found = issues
            .finish(())
            .err()
            .map(|e| e.issues().to_vec())
            .unwrap_or_default();
        (apps, found)
    }

    #[test]
    fn a_valid_app_gets_defaults() {
        let (apps, issues) = check(&[record("com.acme.Blotter", "blotter/index.html")]);
        assert_eq!(issues, []);
        let app = &apps[0];
        assert_eq!(
            (app.key.as_str(), app.size, app.resizable),
            ("com-acme-blotter", Size::DEFAULT, true)
        );
        assert!(matches!(&app.source, AppSource::Bundle { entry, .. } if entry == "/index.html"));
        assert!(app.permissions.is_empty());
    }

    #[test]
    fn every_problem_in_one_app_is_reported() {
        let mut bad = record("has space", "ftp://x/y");
        bad.title = " ".to_owned();
        bad.window = Some(record::WindowOptions {
            width: Some(-5),
            height: Some(i64::MAX),
            resizable: None,
        });
        let (apps, issues) = check(&[bad]);
        assert_eq!(apps, Vec::<App>::new());
        let paths: Vec<&str> = issues.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "apps[0].appId",
                "apps[0].title",
                "apps[0].details.url",
                "apps[0].window"
            ]
        );
        let expected = format!(
            "window size -5x{} is outside 200x150 to 16384x16384",
            i64::MAX
        );
        assert_eq!(issues[3].problem, expected);
        assert_eq!(
            issues[3].fix,
            "change the width or height to fit that range"
        );
        let (_, issues) = check(&[record("x.", "a.html")]);
        assert_eq!(issues[0].fix, key_fix());
    }

    #[test]
    fn fdc3_versions_are_ranges_of_two_numbers() {
        // Ranges from the FDC3 3.0 App Directory, then its other forms.
        for range in [
            "^2.2",
            ">=2.2",
            "2.2",
            "<= 2.3",
            "2.0 - 3.0",
            "~2.2 || >=3.0 <4.0",
        ] {
            assert!(is_fdc3_range(range), "{range}");
        }
        let mut bad = record("a", "a.html");
        for range in ["", "3", "3.0.1", "v3.0", "latest", "3.x", ">="] {
            bad.fdc3_version = Some(range.to_owned());
            let (_, issues) = check(&[bad.clone()]);
            assert_eq!(issues[0].path, "apps[0].fdc3Version", "{range}");
        }
    }

    #[test]
    fn ids_and_keys_must_be_unique() {
        let records = [
            record("blotter", "a.html"),
            record("blotter", "b.html"),
            record("Blotter", "c.html"),
        ];
        let (apps, issues) = check(&records);
        assert_eq!(apps.len(), 1);
        assert_eq!(issues[0].path, "apps[1].appId");
        assert_eq!(
            issues[0].problem,
            "`blotter` is already the appId of another app"
        );
        assert_eq!(issues[1].path, "apps[2].appId");
        assert!(
            issues[1]
                .problem
                .starts_with("`Blotter` and `blotter` differ only in letter case")
        );
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "checks 256 apps, half a minute under Miri; the test step runs it"
    )]
    fn the_app_count_is_capped_at_the_boundary() {
        let max = Limit::Apps.max();
        let records: Vec<record::App> = (0..max)
            .map(|n| record(&format!("app{n}"), "a.html"))
            .collect();
        let (apps, issues) = check(&records);
        assert_eq!((apps.len(), issues.len()), (max, 0));
        let (apps, issues) = check(&vec![record("same", "a.html"); max + 1]);
        assert_eq!(apps, Vec::<App>::new());
        assert_eq!(
            issues[0].problem,
            "apps limit exceeded: 257 is above the maximum of 256"
        );
    }
}
