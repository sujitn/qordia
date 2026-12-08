//! Checks for each app record: its id and key, title, location, window size, listing and
//! intents.

use std::collections::BTreeSet;

use qordia_core::{AppId, AppKey, Limit, Scope};
use qordia_types::manifest_v1::{self as record, Permission};
use qordia_windows::{Kind, Size};

use crate::check::{SPLIT, not_blank, within};
use crate::error::{Issue, Issues};
use crate::intents::check_intents;
use crate::location::{self, Base};
use crate::model::App;
use crate::{auth, listing};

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
    let source = issues.keep(base.resolve(&record.details.url, &at("details.url")));
    let window = record.window.clone().unwrap_or_default();
    let size = window_size(Kind::App, window.width, window.height, &at("window"));
    let size = issues.keep(size);
    let listing = listing::check(record, &at, base, issues);
    let handled = record.interop.as_ref().and_then(|i| i.intents.as_ref());
    let path = at("interop.intents.listensFor");
    let intents = handled.map_or_else(Default::default, |intents| {
        check_intents(&intents.listens_for, Limit::IntentsPerApp, &path, issues)
    });
    for (j, permission) in record.permissions.iter().enumerate() {
        if for_modules_only(*permission) {
            let problem = format!("`{permission}` is for modules only");
            let fix = "remove it from the app";
            issues.push(Issue::new(at(&format!("permissions[{j}]")), problem, fix));
        }
    }
    let listed = record.auth.as_ref().map_or(&[][..], |auth| &auth.scopes);
    let scopes = auth::within_desk(listed, &at("auth.scopes"), scopes, issues);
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

/// The initial size of a window of `kind`, from the `width` and `height` of the object at `path`,
/// each [`Size::DEFAULT`]'s when not given.
///
/// # Errors
///
/// An [`Issue`] at `path` when the size is out of range.
pub fn window_size(
    kind: Kind,
    width: Option<i64>,
    height: Option<i64>,
    path: &str,
) -> Result<Size, Issue> {
    let width = width.unwrap_or(i64::from(Size::DEFAULT.width()));
    let height = height.unwrap_or(i64::from(Size::DEFAULT.height()));
    Size::of(kind, width, height).map_err(|error| {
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

/// Whether only modules may have `permission`. A manifest that grants it to an app is rejected.
/// Every permission is named, so a new one must be placed.
#[must_use]
pub const fn for_modules_only(permission: Permission) -> bool {
    match permission {
        Permission::IntentsResolve
        | Permission::NotificationsManage
        | Permission::BroadcastsIntercept
        | Permission::DeskInspect
        | Permission::ScreenReserve => true,
        Permission::AppsLaunch
        | Permission::WindowsManage
        | Permission::StateShared
        | Permission::WorkspacesManage
        | Permission::AuthSignOut
        | Permission::ChannelsManage => false,
    }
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
            .finish(Some(()))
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
