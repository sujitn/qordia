//! `WindowHost` over Tauri: builds and closes app windows, and reports what happened to the
//! runtime the app manages.

use qordia_core::InstanceId;
use qordia_windows::{Content, HostError, HostEvent, WindowHost, WindowSpec};
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::{bundle_scheme, desk, instance_of, window_label};

/// The `window.fdc3` preload, bundled from `@qordia/sdk-fdc3` by `cargo xtask codegen`.
const PRELOAD: &str = include_str!("generated/preload.js");

/// Opens app windows as Tauri webview windows.
#[derive(Debug)]
pub struct TauriWindowHost<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> TauriWindowHost<R> {
    /// A host for `app`'s windows. Reports go to the `Arc<qordia_runtime::Runtime>` it manages.
    #[must_use]
    pub const fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> WindowHost for TauriWindowHost<R> {
    fn open(&self, spec: WindowSpec) -> Result<(), HostError> {
        let url = webview_url(&spec)?;
        let app = self.app.clone();
        // Building a webview inside an event handler deadlocks on Windows, and the build
        // blocks until the event loop has made the window: build on a blocking worker.
        tauri::async_runtime::spawn_blocking(move || {
            let event = match build(&app, &spec, url) {
                Ok(()) => HostEvent::Opened(spec.instance),
                Err(reason) => HostEvent::OpenFailed {
                    instance: spec.instance,
                    reason,
                },
            };
            report(&app, &event);
        });
        Ok(())
    }

    fn close(&self, instance: &InstanceId) -> Result<(), HostError> {
        let window = self
            .app
            .webview_windows()
            .into_values()
            .find(|window| instance_of(window.label()).as_ref() == Some(instance))
            .ok_or_else(|| HostError::NoSuchWindow(instance.clone()))?;
        window
            .close()
            .map_err(|error| HostError::Failed(error.to_string()))
    }
}

fn webview_url(spec: &WindowSpec) -> Result<WebviewUrl, HostError> {
    match &spec.content {
        Content::Remote(url) => Ok(WebviewUrl::External(url.clone())),
        Content::Bundle { path } => {
            let scheme = bundle_scheme(&spec.key);
            Url::parse(&format!("{scheme}://localhost{path}"))
                .map(WebviewUrl::CustomProtocol)
                .map_err(|error| HostError::Failed(error.to_string()))
        }
    }
}

fn build<R: Runtime>(
    app: &AppHandle<R>,
    spec: &WindowSpec,
    url: WebviewUrl,
) -> Result<(), HostError> {
    let label = window_label(&spec.key, &spec.instance);
    let (width, height) = (f64::from(spec.size.width()), f64::from(spec.size.height()));
    WebviewWindowBuilder::new(app, label, url)
        .initialization_script(preload(spec))
        .title(&spec.title)
        .inner_size(width, height)
        .resizable(spec.resizable)
        .build()
        .map(drop)
        .map_err(|error| HostError::Failed(error.to_string()))
}

/// The preload for the window of `spec`. It runs before the page's own scripts, on every page
/// the window loads, but installs `window.fdc3` only on the app's own origin: not on a sign-in
/// page or a site the app links to. It finds the window's app instance as `QORDIA_IDENTITY` in
/// the function around it, so it leaves no global behind but `window.fdc3`.
fn preload(spec: &WindowSpec) -> String {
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
fn origin(spec: &WindowSpec) -> String {
    let scheme = bundle_scheme(&spec.key);
    match &spec.content {
        Content::Remote(url) => url.origin().ascii_serialization(),
        Content::Bundle { .. } if cfg!(any(windows, target_os = "android")) => {
            format!("http://{scheme}.localhost")
        }
        Content::Bundle { .. } => format!("{scheme}://localhost"),
    }
}

/// Passes a report to the runtime `app` manages. A report the registry rejects is logged.
pub(crate) fn report<R: Runtime>(app: &AppHandle<R>, event: &HostEvent) {
    let Some(runtime) = desk(app) else {
        tracing::warn!(?event, "no runtime to report a window event to");
        return;
    };
    if let Err(error) = runtime.on_host_event(event) {
        tracing::warn!(%error, ?event, "window report rejected");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_core::fakes::SequentialIdGen;
    use qordia_core::{AppId, AppKey};
    use qordia_windows::Size;

    fn spec(content: Content) -> WindowSpec {
        let app = AppId::parse("Blotter").unwrap();
        WindowSpec {
            key: AppKey::of(&app).unwrap(),
            app,
            instance: InstanceId::generate(&SequentialIdGen::new()),
            title: "Blotter".to_owned(),
            content,
            size: Size::DEFAULT,
            resizable: true,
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
}
