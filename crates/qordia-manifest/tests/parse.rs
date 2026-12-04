//! `parse` end to end: whole manifests in, a checked `Manifest` or a list of issues out.
#![cfg(test)]

use qordia_core::{AppId, Limit};
use qordia_manifest::{AppSource, Issue, Permission, parse};
use url::Url;

/// The richest application example in the FDC3 2.2 App Directory schema
/// (`/components/examples/MyAppDefinition`), with the two vendor names under
/// `hostManifests` and one vendor-specific key replaced by neutral ones.
const APPD_EXAMPLE: &str = include_str!("fixtures/appd-v2-example.json");

fn local() -> Url {
    Url::parse("file:///C:/desk/qordia.json").unwrap()
}

/// A manifest with `apps`, `platform` fields after `id` and `name`, and top-level fields
/// after `apps`. Each of the extras starts with a comma.
fn manifest(apps: &str, platform: &str, top: &str) -> String {
    format!(r#"{{"platform": {{"id": "acme", "name": "Acme"{platform}}}, "apps": [{apps}]{top}}}"#)
}

fn issues(text: &str) -> Vec<Issue> {
    parse(text.as_bytes(), &local())
        .unwrap_err()
        .issues()
        .to_vec()
}

const BLOTTER: &str = r#"{"appId": "blotter", "title": "Blotter", "type": "web", "details": {"url": "blotter/index.html"}}"#;
const CHART: &str = r#"{"appId": "chart", "title": "Chart", "type": "web", "details": {"url": "https://charts.acme.example/"}, "permissions": ["apps.launch"], "window": {"width": 640, "height": 480, "resizable": false}}"#;

#[test]
fn the_fdc3_appd_example_is_accepted_field_for_field() {
    let found = issues(&manifest(APPD_EXAMPLE, "", ""));
    // Every AppD field parses; the issues are Qordia's rule against plain http.
    let paths: Vec<&str> = found.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "apps[0].details.url",
            "apps[0].icons[0].src",
            "apps[0].screenshots[0].src",
            "apps[0].screenshots[1].src"
        ]
    );
    assert!(
        found
            .iter()
            .all(|i| i.problem.ends_with("is not https or http on localhost"))
    );

    let https = APPD_EXAMPLE.replace("http://", "https://");
    let parsed = parse(manifest(&https, "", "").as_bytes(), &local()).unwrap();
    let app = &parsed.apps()[0];
    assert_eq!(app.title, "My Application");
    assert_eq!(app.listing.version.as_deref(), Some("1.0.0"));
    assert_eq!(
        app.listing.tooltip.as_deref(),
        Some("My example application definition")
    );
    assert_eq!(app.listing.icons[0].size.as_deref(), Some("256x256"));
    assert_eq!(
        app.listing.screenshots[1].label.as_deref(),
        Some("The second screenshot of my example app")
    );
    let intents: Vec<&str> = app.intents.keys().map(String::as_str).collect();
    assert_eq!(intents, ["ViewChart", "myApp.GetPrice"]);
    let price = &app.intents["myApp.GetPrice"];
    assert_eq!(price.contexts, ["fdc3.instrument"]);
    assert_eq!(price.result_type.as_deref(), Some("myApp.quote"));
}

/// A manifest with one app whose `interop.intents.listensFor` holds `intents`.
fn handling(intents: &str) -> String {
    one_app(&format!(
        r#", "interop": {{"intents": {{"listensFor": {{{intents}}}}}}}"#
    ))
}

#[test]
fn intents_and_their_context_types_must_be_names_apps_can_send() {
    let long = "c".repeat(Limit::IdLength.max() + 1);
    let found = issues(&handling(&format!(
        r#"" ": {{"contexts": ["fdc3.instrument"]}}, "ViewChart ": {{"contexts": []}},
           "ViewNews": {{"contexts": ["fdc3.instrument", "", "{long}"], "resultType": ""}},
           "a\"] ": {{"contexts": []}}"#
    )));
    let at = "apps[0].interop.intents.listensFor";
    let paths: Vec<&str> = found.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            format!(r#"{at}[" "]"#),
            format!(r#"{at}["ViewChart "]"#),
            format!(r#"{at}["ViewNews"].contexts[1]"#),
            format!(r#"{at}["ViewNews"].contexts[2]"#),
            format!(r#"{at}["ViewNews"].resultType"#),
            format!(r#"{at}["a\"] "]"#),
        ]
    );
    let problems: Vec<&str> = found.iter().map(|i| i.problem.as_str()).collect();
    assert_eq!(
        problems[..3],
        [
            "it is empty",
            "`ViewChart ` has spaces at either end",
            "it is empty",
        ]
    );
    assert!(problems[3].starts_with("id_length limit exceeded"));
    assert_eq!(found[3].fix, "shorten it to 256 bytes or fewer");
    assert_eq!(problems[4], "it is empty");
    assert_eq!(
        found[0].fix,
        "name it as apps raise it, such as `ViewChart`"
    );
}

/// A manifest with one app that has the extra fields `fields`, starting with a comma.
fn one_app(fields: &str) -> String {
    let app = format!(
        r#"{{"appId": "a", "title": "A", "type": "web", "details": {{"url": "a.html"}}{fields}}}"#
    );
    manifest(&app, "", "")
}

#[test]
fn images_resolve_to_urls_other_apps_can_load() {
    let icon = |src: &str| one_app(&format!(r#", "icons": [{{"src": "{src}"}}]"#));
    let found = issues(&icon("icons/a.png"));
    assert_eq!(found[0].path, "apps[0].icons[0].src");
    assert_eq!(
        found[0].problem,
        "`icons/a.png` is a local file, which other apps cannot load"
    );
    assert_eq!(
        issues(&icon("http://acme.example/a.png"))[0].path,
        "apps[0].icons[0].src"
    );

    let remote = Url::parse("https://desks.acme.example/trading/qordia.json").unwrap();
    let parsed = parse(icon("icons/a.png").as_bytes(), &remote).unwrap();
    let src = &parsed.apps()[0].listing.icons[0].src;
    assert_eq!(src, "https://desks.acme.example/trading/icons/a.png");
}

#[test]
fn a_full_manifest_becomes_typed_apps_and_workspaces() {
    const TOP: &str = r#", "workspaces": [{"id": "trading", "title": "Trading", "apps": [{"appId": "blotter"}, {"appId": "chart"}]}], "modules": [{"source": "@qordia/dock"}], "auth": {"issuer": "https://login.acme.example", "clientId": "desk"}, "state": {"defaults": {"workspace": "Morning"}}"#;
    let extra = r#", "icon": "branding/icon.png", "startWorkspace": "trading""#;
    let text = manifest(&format!("{BLOTTER}, {CHART}"), extra, TOP);
    let parsed = parse(text.as_bytes(), &local()).unwrap();
    assert_eq!(parsed.desk_id(), "acme");
    assert_eq!(
        parsed.platform().icon.as_ref().map(Url::as_str),
        Some("file:///C:/desk/branding/icon.png")
    );
    let chart = parsed.app(&AppId::parse("chart").unwrap()).unwrap();
    assert_eq!(
        (chart.size.width(), chart.size.height(), chart.resizable),
        (640, 480, false)
    );
    assert!(chart.permissions.contains(&Permission::AppsLaunch));
    assert!(
        matches!(&chart.source, AppSource::Remote(url) if url.as_str() == "https://charts.acme.example/")
    );
    let start = parsed.start_workspace().unwrap();
    assert_eq!(
        start.apps.iter().map(AppId::as_str).collect::<Vec<_>>(),
        ["blotter", "chart"]
    );
    assert_eq!(parsed.workspaces().len(), 1);
    let workspace = parsed.state().workspace.as_ref().unwrap();
    assert_eq!(workspace.as_str(), "Morning");
}

#[test]
fn a_manifest_from_the_network_is_named_after_its_host() {
    let remote = Url::parse("https://desks.acme.example/trading/qordia.json").unwrap();
    let parsed = parse(manifest(BLOTTER, "", "").as_bytes(), &remote).unwrap();
    assert_eq!(parsed.desk_id(), "acme.https.desks.acme.example-3a443");
    assert!(
        matches!(&parsed.apps()[0].source, AppSource::Remote(url) if url.as_str() == "https://desks.acme.example/trading/blotter/index.html")
    );
    assert_eq!(parsed.start_workspace(), None);
}

#[test]
fn platform_problems_are_reported_together() {
    let text = r#"{"platform": {"id": "Acme Desk", "name": " ", "icon": "../icon.png", "startWorkspace": "nope"}, "apps": []}"#;
    let found = issues(text);
    let paths: Vec<&str> = found.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "platform.id",
            "platform.name",
            "platform.icon",
            "platform.startWorkspace"
        ]
    );
    assert!(found[0].fix.contains("acme-trading"));
    let too_long = "a".repeat(Limit::DeskIdLength.max() + 1);
    for id in ["-acme", "acme-", "a.b", &too_long] {
        let text = manifest("", "", "").replace(r#""acme""#, &format!("\"{id}\""));
        assert_eq!(issues(&text)[0].path, "platform.id", "{id}");
    }
}

#[test]
fn workspaces_must_be_unique_and_name_known_apps() {
    let workspaces = r#", "workspaces": [
        {"id": "a", "title": "A", "apps": [{"appId": "blotter"}, {"appId": "ghost"}]},
        {"id": "a", "title": "Again", "apps": []},
        {"id": "b c", "title": "", "apps": []}]"#;
    let found = issues(&manifest(BLOTTER, "", workspaces));
    let paths: Vec<&str> = found.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "workspaces[0].apps[1].appId",
            "workspaces[1].id",
            "workspaces[2].id",
            "workspaces[2].title"
        ]
    );
    assert_eq!(
        found[0].problem,
        "`ghost` is not the appId of any app in `apps`"
    );
}

/// A top-level `field` holding `count` copies of `item`.
fn top_list(field: &str, count: usize, item: &str) -> String {
    format!(r#", "{field}": [{}]"#, vec![item; count].join(","))
}

/// `count` items made by `item`, joined by commas.
fn items(count: usize, item: impl Fn(usize) -> String) -> String {
    (0..count).map(item).collect::<Vec<_>>().join(",")
}

/// Checks that the manifest `with(count)` parses with `limit.max()` items, and that one more
/// is refused at `path`.
fn capped(path: &str, limit: Limit, with: impl Fn(usize) -> String) {
    let max = limit.max();
    assert!(
        parse(with(max).as_bytes(), &local()).is_ok(),
        "{path} at max"
    );
    let over = issues(&with(max + 1));
    assert_eq!(over[0].path, path);
    let expected = format!(
        "{} limit exceeded: {} is above the maximum of {max}",
        limit.name(),
        max + 1
    );
    assert_eq!(over[0].problem, expected);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "parses hundreds of entries, slow under Miri; the test step runs it"
)]
fn collection_caps_hold_at_the_boundary() {
    capped("workspaces", Limit::Workspaces, |count| {
        let each = items(count, |n| {
            format!(r#"{{"id": "w{n}", "title": "W", "apps": []}}"#)
        });
        manifest("", "", &format!(r#", "workspaces": [{each}]"#))
    });
    capped("modules", Limit::Modules, |count| {
        let each = items(count, |_| r#"{"source": "m"}"#.to_owned());
        manifest("", "", &format!(r#", "modules": [{each}]"#))
    });
    let intents = "apps[0].interop.intents.listensFor";
    capped(intents, Limit::IntentsPerApp, |count| {
        let each = items(count, |n| {
            format!(r#""I{n}": {{"contexts": ["fdc3.instrument"]}}"#)
        });
        handling(&each)
    });
    capped(
        &format!(r#"{intents}["ViewChart"].contexts"#),
        Limit::ContextTypesPerIntent,
        |count| {
            let each = items(count, |n| format!(r#""c{n}""#));
            handling(&format!(r#""ViewChart": {{"contexts": [{each}]}}"#))
        },
    );
    for field in ["icons", "screenshots"] {
        capped(&format!("apps[0].{field}"), Limit::ImagesPerApp, |count| {
            let each = items(count, |_| {
                r#"{"src": "https://acme.example/i.png"}"#.to_owned()
            });
            one_app(&format!(r#", "{field}": [{each}]"#))
        });
    }
    let entries = top_list("apps", Limit::Windows.max() + 1, r#"{"appId": "blotter"}"#);
    let crowded = manifest(
        BLOTTER,
        "",
        &format!(r#", "workspaces": [{{"id": "w", "title": "W"{entries}}}]"#),
    );
    assert_eq!(issues(&crowded)[0].path, "workspaces[0].apps");
}

#[test]
fn reports_are_capped() {
    let max = Limit::ManifestIssues.max();
    let bad = (0..max + 3).map(|n| {
        format!(
            r#"{{"appId": "a {n}", "title": "T", "type": "web", "details": {{"url": "x.html"}}}}"#
        )
    });
    let found = issues(&manifest(&bad.collect::<Vec<_>>().join(","), "", ""));
    assert_eq!(found.len(), max);
}

#[test]
fn every_issue_has_a_path_and_a_fix() {
    let cases = [
        "not json".to_owned(),
        r#"{"platform": {"id": "a", "name": "A"}, "apps": [], "extra": 1}"#.to_owned(),
        manifest(
            &BLOTTER.replace("blotter/index.html", "http://intranet/app"),
            "",
            "",
        ),
        manifest(&format!("{BLOTTER}, {BLOTTER}"), "", ""),
    ];
    for text in cases {
        for issue in issues(&text) {
            assert!(
                !issue.path.is_empty() && !issue.problem.is_empty() && !issue.fix.is_empty(),
                "{issue}"
            );
        }
    }
    let location = Url::parse("http://example.com/qordia.json").unwrap();
    assert_eq!(
        parse(manifest("", "", "").as_bytes(), &location)
            .unwrap_err()
            .issues()[0]
            .path,
        "."
    );
}
