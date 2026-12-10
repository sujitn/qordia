//! `WindowHost` over Tauri: builds, places and closes app and module windows.

use std::sync::{Arc, Mutex};

use qordia_core::{InstanceId, lock};
use qordia_windows::{
    Area, Corner, HostError, Kind, Monitor, Position, Size, Spot, Strip, WindowHost, WindowSpec,
};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Runtime,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

use crate::edges;
use crate::environment::build_window;
use crate::reports::{News, Reports};
use crate::sign_in::{SIGN_IN, raise};
use crate::webview::{may_visit, origin, preload, webview_url};
use crate::{page_of, window_label, window_of};

/// Whether the windows of apps are hidden, held while they are shown or hidden.
#[derive(Default)]
pub(crate) struct Hidden(Mutex<bool>);

/// Shows `window`, an app's, unless those are hidden.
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
        // A module's window hides when asked to close, so it is destroyed instead.
        self.ask(instance, |window| match page_of(window.label()) {
            Some((Kind::Module, _)) => window.destroy(),
            _ => window.close(),
        })
    }

    fn move_to(&self, instance: &InstanceId, spot: Spot) -> Result<(), HostError> {
        self.ask(instance, |window| window.set_position(position(spot)))
    }

    fn reserve(&self, instance: &InstanceId, strip: Option<Strip>) -> Result<(), HostError> {
        if !self.keeps_edges() {
            return Ok(());
        }
        self.ask(instance, |window| {
            edges::want(&self.app, instance, strip);
            let (window, instance) = (window.clone(), instance.clone());
            // On the main thread, which owns the window, as the shell expects.
            let apply = move || edges::apply(&window, &instance);
            self.app.run_on_main_thread(apply)
        })
    }

    fn keeps_edges(&self) -> bool {
        cfg!(windows)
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
            // tao gives the keyboard only to a window it counts shown, and not to one shown
            // quietly. A hidden window stays hidden.
            if window.is_visible()? {
                window.show()?;
            }
            window.unminimize()?;
            window.set_focus()
        })
    }

    fn show(&self, instance: &InstanceId, shown: bool) -> Result<(), HostError> {
        self.ask(instance, |window| {
            if shown {
                show_quietly(window)
            } else {
                hide(window)
            }
        })
    }

    fn reload(&self, instance: &InstanceId) -> Result<(), HostError> {
        self.ask(instance, WebviewWindow::reload)
    }

    fn show_apps(&self, shown: bool) {
        let hidden = self.app.state::<Hidden>();
        let mut hidden = lock(&hidden.0);
        *hidden = !shown;
        let mut windows = self.app.webview_windows();
        windows.remove(SIGN_IN);
        // Modules' windows show only when their modules want them shown.
        windows.retain(|label, _| !matches!(page_of(label), Some((Kind::Module, _))));
        if shown {
            edges::look_later(&self.app);
        }
        for (label, window) in windows {
            let done = if shown { window.show() } else { window.hide() };
            if let Err(error) = done {
                tracing::warn!(label, %error, "cannot show or hide a window");
            }
        }
    }

    fn show_sign_in(&self, shown: bool) {
        if let Some(page) = self.app.get_webview_window(SIGN_IN) {
            // It reloads to show the session as it is now.
            let done = if shown { page.reload() } else { page.close() };
            if let Err(error) = done {
                tracing::warn!(%error, "cannot reload or close the sign-in page");
            }
        }
        if shown {
            raise(&self.app);
        }
    }

    fn raise_sign_in(&self) {
        raise(&self.app);
    }

    fn quit(&self) {
        self.app.exit(0);
    }
}

/// Shows `window` and leaves the keyboard where it is. tao gives the keyboard to each window it
/// shows, so on Windows the system shows it, and tao counts it hidden until [`WindowHost::focus`].
fn show_quietly<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    if window.is_maximized()? {
        edges::look_later(window.app_handle());
    }
    #[cfg(windows)]
    if system_show(window, winsafe::co::SW::SHOWNOACTIVATE)? {
        return Ok(());
    }
    window.show()
}

/// Hides `window`, whether tao or the system showed it.
fn hide<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    window.hide()?;
    #[cfg(windows)]
    system_show(window, winsafe::co::SW::HIDE)?;
    Ok(())
}

/// Has Windows show or hide `window`, as `command` says, and waits until it has. Answers false
/// when the system does not list it, as in tests. tao still counts a window shown this way hidden,
/// and hides it when any of its flags changes: only `focus` and `hide` may change those of a
/// module's window.
#[cfg(windows)]
fn system_show<R: Runtime>(
    window: &WebviewWindow<R>,
    command: winsafe::co::SW,
) -> tauri::Result<bool> {
    let Some(hwnd) = system_handle(window)? else {
        return Ok(false);
    };
    // It answers whether the window was visible before.
    let _was = hwnd.ShowWindow(command);
    Ok(true)
}

/// The system's handle of `window`, or none when the system does not list it, as in tests. It
/// looks for the window among the system's, since making a handle of its own from tao's takes
/// `unsafe`.
#[cfg(windows)]
pub(crate) fn system_handle<R: Runtime>(
    window: &WebviewWindow<R>,
) -> tauri::Result<Option<winsafe::HWND>> {
    let ours = window.hwnd()?.0;
    let mut found = None;
    let listed = winsafe::EnumWindows(|hwnd| {
        let ending = hwnd.ptr() == ours;
        if ending {
            found = Some(hwnd);
        }
        !ending
    });
    // Stopping at the window makes the listing fail, which then does not count.
    if found.is_some() {
        return Ok(found);
    }
    listed
        .map(|()| None)
        .map_err(|error| std::io::Error::other(error).into())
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

/// The area at `at`, `size` large.
pub(crate) const fn area(at: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Area {
    Area {
        x: at.x,
        y: at.y,
        width: size.width,
        height: size.height,
    }
}

pub(crate) fn monitor(monitor: &tauri::Monitor) -> Monitor {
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

fn build<R: Runtime>(
    app: &AppHandle<R>,
    spec: &WindowSpec,
    url: WebviewUrl,
) -> Result<(), HostError> {
    let label = window_label(spec.kind, &spec.key, &spec.instance);
    let (kind, home) = (spec.kind, origin(spec));
    let axes = |size: Size| (f64::from(size.width()), f64::from(size.height()));
    let ((width, height), (min_width, min_height)) = (axes(spec.size), axes(Size::min(spec.kind)));
    let mut builder = WebviewWindowBuilder::new(app, label, url)
        .initialization_script(preload(spec))
        .title(&spec.title)
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .resizable(spec.resizable)
        .decorations(spec.style.frame)
        .always_on_top(spec.style.always_on_top)
        .skip_taskbar(!spec.style.taskbar)
        .focusable(spec.focusable)
        .on_navigation(move |url| may_visit(kind, &home, url));
    if kind == Kind::Module {
        // With a shadow, Windows puts an invisible frame around a frameless window, and its
        // content would not be where its module puts it. Its webview would take the keyboard as
        // it is made, though hidden: the window gets it when its module asks.
        builder = builder.visible(false).shadow(false).focused(false);
    }
    match spec.spot {
        Some(Spot::Position(Position { x, y })) => builder = builder.position(x.into(), y.into()),
        // The builder takes no physical pixels, so it moves there before anyone sees it.
        Some(Spot::Corner(_)) => builder = builder.visible(false),
        None => {}
    }
    let window = build_window(builder, app).map_err(HostError::Failed)?;
    let failed = |error: tauri::Error| HostError::Failed(error.to_string());
    if let Some(spot @ Spot::Corner(_)) = spec.spot {
        window.set_position(position(spot)).map_err(failed)?;
    }
    match kind {
        Kind::App => opened(&window).map_err(failed),
        Kind::Module => Ok(()),
    }
}
