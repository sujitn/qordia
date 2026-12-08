//! What a window of an app or a module loads: its address, the preload that connects its
//! pages, and the pages it may go to.

use qordia_windows::{Content, HostError, Kind, WindowSpec};
use tauri::WebviewUrl;
use url::Url;

use crate::{bundle_scheme, prefix};

/// The `window.fdc3` preload, bundled from `@qordia/sdk-fdc3` by `cargo xtask codegen`.
const PRELOAD: &str = include_str!("generated/preload.js");

/// Where the window of `spec` opens.
pub(crate) fn webview_url(spec: &WindowSpec) -> Result<WebviewUrl, HostError> {
    match &spec.content {
        Content::Remote(url) => Ok(WebviewUrl::External(url.clone())),
        Content::Bundle { path } => {
            let scheme = bundle_scheme(spec.kind, &spec.key);
            Url::parse(&format!("{scheme}://localhost{path}"))
                .map(WebviewUrl::CustomProtocol)
                .map_err(|error| HostError::Failed(error.to_string()))
        }
    }
}

/// Whether a window of `kind`, whose pages are at `home`, may go to `url`. Tauri gives a page on
/// any of the runtime's schemes the window's local capability, so no window goes to another app's
/// or module's page, or the sign-in page. A module's window stays on its own page.
pub(crate) fn may_visit(kind: Kind, home: &str, url: &Url) -> bool {
    let at_home = url.as_str().strip_prefix(home);
    at_home.is_some_and(|rest| rest.starts_with('/')) || (kind == Kind::App && !served_here(url))
}

/// Whether `url` is on one of the runtime's schemes: Tauri's own, or an app's or a module's. On
/// Windows and Android, Tauri serves scheme `x` as `http://x.localhost`, and goes by the first
/// part of the name.
fn served_here(url: &Url) -> bool {
    let scheme = if cfg!(any(windows, target_os = "android")) {
        let name = url
            .host_str()
            .and_then(|host| host.strip_suffix(".localhost"));
        name.and_then(|name| name.split('.').next())
            .unwrap_or_default()
    } else {
        url.scheme()
    };
    let bundle = |kind| {
        scheme
            .strip_prefix(prefix(kind))
            .is_some_and(|r| r.starts_with('-'))
    };
    matches!(scheme, "tauri" | "ipc" | "asset") || bundle(Kind::App) || bundle(Kind::Module)
}

/// The preload for the window of `spec`. It runs before the page's own scripts, on every page
/// the window loads, but installs `window.fdc3` only on the app's own origin: not on a sign-in
/// page or a site the app links to. It finds the window's app instance as `QORDIA_IDENTITY` in
/// the function around it, so it leaves no globals behind but `window.fdc3` and the page's
/// connection, `window.__QORDIA__`.
pub(crate) fn preload(spec: &WindowSpec) -> String {
    let origin = serde_json::Value::String(origin(spec));
    let identity = serde_json::json!({
        "appId": spec.app.as_str(),
        "instanceId": spec.instance.to_string(),
    });
    format!(
        "(function () {{\n\"use strict\";\nif (location.origin !== {origin}) return;\nconst QORDIA_IDENTITY = {identity};\n{PRELOAD}\n}})();\n"
    )
}

/// The origin of the app's pages, as `location.origin` gives it. Tauri serves a custom scheme
/// as `http://<scheme>.localhost` on Windows and Android, and as `<scheme>://localhost`
/// elsewhere.
pub(crate) fn origin(spec: &WindowSpec) -> String {
    let scheme = bundle_scheme(spec.kind, &spec.key);
    match &spec.content {
        Content::Remote(url) => url.origin().ascii_serialization(),
        Content::Bundle { .. } if cfg!(any(windows, target_os = "android")) => {
            format!("http://{scheme}.localhost")
        }
        Content::Bundle { .. } => format!("{scheme}://localhost"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_core::fakes::SequentialIdGen;
    use qordia_core::{AppId, AppKey, InstanceId};
    use qordia_windows::{Size, Style};

    fn spec(content: Content) -> WindowSpec {
        let app = AppId::parse("Blotter").unwrap();
        WindowSpec {
            kind: Kind::App,
            key: AppKey::of(&app).unwrap(),
            app,
            instance: InstanceId::generate(&SequentialIdGen::new()),
            title: "Blotter".to_owned(),
            content,
            spot: None,
            size: Size::DEFAULT,
            resizable: true,
            focusable: true,
            style: Style::NORMAL,
        }
    }

    #[test]
    fn bundles_load_from_their_own_scheme() {
        let url = webview_url(&spec(Content::Bundle {
            path: "/index.html?x=1".to_owned(),
        }))
        .unwrap();
        let WebviewUrl::CustomProtocol(url) = url else {
            panic!("{url:?}")
        };
        assert_eq!(url.as_str(), "app-blotter://localhost/index.html?x=1");
        let remote = Url::parse("https://charts.acme.example/").unwrap();
        let url = webview_url(&spec(Content::Remote(remote.clone()))).unwrap();
        assert!(matches!(url, WebviewUrl::External(u) if u == remote));
    }

    #[test]
    fn the_preload_names_its_window_in_a_scope_of_its_own() {
        let spec = spec(Content::Remote(
            Url::parse("https://a.example:8443/app/").unwrap(),
        ));
        let script = preload(&spec);
        let identity = format!(
            r#"const QORDIA_IDENTITY = {{"appId":"Blotter","instanceId":"{}"}};"#,
            spec.instance
        );
        assert!(script.starts_with("(function () {"), "{}", &script[..40]);
        assert!(script.contains(r#"if (location.origin !== "https://a.example:8443") return;"#));
        assert!(script.contains(&identity));
        assert!(script.contains(PRELOAD.trim_end()));
        assert!(script.ends_with("})();\n"));
    }

    #[test]
    fn a_bundles_pages_have_the_origin_tauri_serves_its_scheme_under() {
        let bundle = spec(Content::Bundle {
            path: "/index.html".to_owned(),
        });
        let expected = if cfg!(windows) {
            "http://app-blotter.localhost"
        } else {
            "app-blotter://localhost"
        };
        assert_eq!(origin(&bundle), expected);
    }

    /// The address of `path` on `scheme`, as Tauri serves it on this platform.
    fn served(scheme: &str, path: &str) -> String {
        if cfg!(windows) {
            format!("http://{scheme}.localhost{path}")
        } else {
            format!("{scheme}://localhost{path}")
        }
    }

    #[test]
    fn no_window_goes_to_another_page_of_the_runtimes_and_a_modules_stays_on_its_own() {
        let bundle = spec(Content::Bundle {
            path: "/".to_owned(),
        });
        let mut module = bundle.clone();
        module.kind = Kind::Module;
        let (app, module) = (origin(&bundle), origin(&module));
        let visits =
            |kind, home: &str, page: &str| may_visit(kind, home, &Url::parse(page).unwrap());
        for (kind, home) in [(Kind::App, &app), (Kind::Module, &module)] {
            assert!(visits(kind, home, &format!("{home}/index.html?x=1")));
            for scheme in ["app-chart", "module-acme-dock", "tauri"] {
                assert!(!visits(kind, home, &served(scheme, "/")), "{scheme}");
            }
        }
        for page in ["https://login.acme.example/", "http://localhost:5173/"] {
            assert!(visits(Kind::App, &app, page));
            assert!(!visits(Kind::Module, &module, page));
        }
        // An address that only starts with the module's origin is not its page. On Windows it is
        // a site of its own, where an app may go; elsewhere it is on the module's scheme.
        let elsewhere = format!("{module}.acme.example/");
        assert_eq!(visits(Kind::App, &app, &elsewhere), cfg!(windows));
        assert!(!visits(Kind::Module, &module, &elsewhere));
    }
}
