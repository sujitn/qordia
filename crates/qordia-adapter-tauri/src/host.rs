//! `WindowHost` over Tauri: builds, places and closes app windows.

use std::sync::{Arc, Mutex};

use qordia_core::{InstanceId, lock};
use qordia_windows::{
    Area, Content, Corner, HostError, Monitor, Position, Size, Spot, WindowHost, WindowSpec,
};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Runtime,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use url::Url;

use crate::launcher::{LAUNCHER, show_launcher};
use crate::reports::{News, Reports};
use crate::{bundle_scheme, window_label, window_of};

/// The `window.fdc3` preload, bundled from `@qordia/sdk-fdc3` by `cargo xtask codegen`.
const PRELOAD: &str = include_str!("generated/preload.js");

/// Whether the windows of apps are hidden, held while they are shown or hidden.
#[derive(Default)]
pub(crate) struct Hidden(Mutex<bool>);

/// Shows `window`, an app's or its intent resolver, unless those are hidden.
pub(crate) fn opened<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    let hidden = window.state::<Hidden>();
    let hidden = lock(&hidden.0);
    if *hidden {
        window.hide()
    } else {
        window.show()
    }
}

/// Opens app windows as Tauri webview windows.
#[derive(Debug)]
pub struct TauriWindowHost<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> TauriWindowHost<R> {
    /// A host for `app`'s windows. The plugin reports on them to the
    /// `Arc<qordia_runtime::Runtime>` the app manages.
    #[must_use]
    pub const fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }

    /// Asks the window of `instance` for something.
    fn ask(
        &self,
        instance: &InstanceId,
        request: impl FnOnce(&WebviewWindow<R>) -> tauri::Result<()>,
    ) -> Result<(), HostError> {
        let window = window_of(&self.app, instance);
        let window = window.ok_or_else(|| HostError::NoSuchWindow(instance.clone()))?;
        request(&window).map_err(|error| HostError::Failed(error.to_string()))
    }
}

impl<R: Runtime> WindowHost for TauriWindowHost<R> {
    fn open(&self, spec: WindowSpec) -> Result<(), HostError> {
        let url = webview_url(&spec)?;
        let app = self.app.clone();
        // Building a webview inside an event handler deadlocks on Windows, and the build
        // blocks until the event loop has made the window: build on a blocking worker.
        tauri::async_runtime::spawn_blocking(move || {
            let news = match build(&app, &spec, url) {
                Ok(()) => News::Opened,
                Err(reason) => News::OpenFailed(reason),
            };
            app.state::<Arc<Reports>>().add(spec.instance, news);
        });
        Ok(())
    }

    fn close(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.ask(instance, WebviewWindow::close)
    }

    fn move_to(&self, instance: &InstanceId, spot: Spot) -> Result<(), HostError> {
        self.ask(instance, |window| window.set_position(position(spot)))
    }

    fn monitors(&self) -> Vec<Monitor> {
        monitors(&self.app)
            .inspect_err(|error| tracing::warn!(%error, "cannot list the monitors"))
            .unwrap_or_default()
    }

    fn resize(&self, instance: &InstanceId, size: Size) -> Result<(), HostError> {
        let size = LogicalSize::new(size.width(), size.height());
        self.ask(instance, |window| window.set_size(size))
    }

    fn focus(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.ask(instance, |window| {
            window.unminimize()?;
            window.set_focus()
        })
    }

    fn show(&self, instance: &InstanceId, shown: bool) -> Result<(), HostError> {
        self.ask(
            instance,
            |window| {
                if shown { window.show() } else { window.hide() }
            },
        )
    }

    fn show_apps(&self, shown: bool) {
        let hidden = self.app.state::<Hidden>();
        let mut hidden = lock(&hidden.0);
        *hidden = !shown;
        let mut windows = self.app.webview_windows();
        windows.remove(LAUNCHER);
        for (label, window) in windows {
            let done = if shown { window.show() } else { window.hide() };
            if let Err(error) = done {
                tracing::warn!(label, %error, "cannot show or hide a window");
            }
        }
    }

    fn show_launcher(&self, shown: bool) {
        if let Some(launcher) = self.app.get_webview_window(LAUNCHER) {
            // It reloads to show the session as it is now.
            let done = if shown {
                launcher.reload()
            } else {
                launcher.close()
            };
            if let Err(error) = done {
                tracing::warn!(%error, "cannot reload or close the launcher");
            }
        }
        if shown {
            show_launcher(&self.app);
        }
    }

    fn quit(&self) {
        self.app.exit(0);
    }
}

fn position(spot: Spot) -> tauri::Position {
    match spot {
        Spot::Position(Position { x, y }) => LogicalPosition::new(x, y).into(),
        Spot::Corner(Corner { x, y, .. }) => PhysicalPosition::new(x, y).into(),
    }
}

/// The monitors, with the primary one first.
fn monitors<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Vec<Monitor>> {
    let mut monitors = app.available_monitors()?;
    // The primary one is at the origin.
    monitors.sort_by_key(|monitor| *monitor.position() != PhysicalPosition::new(0, 0));
    Ok(monitors.iter().map(monitor).collect())
}

fn monitor(monitor: &tauri::Monitor) -> Monitor {
    let area = |at: PhysicalPosition<i32>, size: PhysicalSize<u32>| Area {
        x: at.x,
        y: at.y,
        width: size.width,
        height: size.height,
    };
    let work = monitor.work_area();
    Monitor {
        name: monitor.name().cloned(),
        area: area(*monitor.position(), *monitor.size()),
        work: area(work.position, work.size),
        dpi: dpi(monitor.scale_factor()),
    }
}

/// The pixels per inch of something scaled by `factor`.
pub(crate) fn dpi(factor: f64) -> u32 {
    LogicalSize::new(96, 96).to_physical(factor).width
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
    let axes = |size: Size| (f64::from(size.width()), f64::from(size.height()));
    let ((width, height), (min_width, min_height)) = (axes(spec.size), axes(Size::MIN));
    let mut builder = WebviewWindowBuilder::new(app, label, url)
        .initialization_script(preload(spec))
        .title(&spec.title)
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .resizable(spec.resizable);
    match spec.spot {
        Some(Spot::Position(Position { x, y })) => builder = builder.position(x.into(), y.into()),
        // The builder takes no physical pixels, so it moves there before anyone sees it.
        Some(Spot::Corner(_)) => builder = builder.visible(false),
        None => {}
    }
    let built = builder.build().and_then(|window| {
        if let Some(spot @ Spot::Corner(_)) = spec.spot {
            window.set_position(position(spot))?;
        }
        opened(&window)
    });
    built.map_err(|error| HostError::Failed(error.to_string()))
}

/// The preload for the window of `spec`. It runs before the page's own scripts, on every page
/// the window loads, but installs `window.fdc3` only on the app's own origin: not on a sign-in
/// page or a site the app links to. It finds the window's app instance as `QORDIA_IDENTITY` in
/// the function around it, so it leaves no globals behind but `window.fdc3` and the page's
/// connection, `window.__QORDIA__`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use qordia_core::fakes::SequentialIdGen;
    use qordia_core::{AppId, AppKey};
    use qordia_windows::{Kind, Style};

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
}
