//! `WindowHost` over Tauri: builds and closes app windows, and reports what happened to the
//! runtime the app manages.

use qordia_core::InstanceId;
use qordia_windows::{Content, HostError, HostEvent, WindowHost, WindowSpec};
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};
use url::Url;

use crate::{bundle_scheme, desk, instance_of, window_label};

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
        .title(&spec.title)
        .inner_size(width, height)
        .resizable(spec.resizable)
        .build()
        .map(drop)
        .map_err(|error| HostError::Failed(error.to_string()))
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
        WindowSpec {
            instance: InstanceId::generate(&SequentialIdGen::new()),
            key: AppKey::of(&AppId::parse("Blotter").unwrap()).unwrap(),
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
}
