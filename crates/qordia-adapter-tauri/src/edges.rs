//! Strips along an edge of the primary monitor that module windows keep, as app bars of the
//! Windows shell (ADR 0010). Elsewhere no window keeps one. The app bars live on the main thread,
//! which owns the windows, so nothing else touches them while the shell is asked about one.

use std::collections::BTreeMap;
use std::sync::Mutex;

use qordia_core::{InstanceId, lock};
use qordia_windows::Strip;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

#[cfg(windows)]
pub(crate) use shell::hold;
#[cfg(windows)]
use shell::{Held, keep};

/// The strips the windows are to keep, and the app bars of those that keep one.
#[derive(Default)]
pub(crate) struct Edges {
    /// The strip each window is to keep, as last asked. The main thread applies it, so a request
    /// made there, which runs at once, and those that were waiting for it end as asked last.
    wanted: Mutex<BTreeMap<InstanceId, Strip>>,
    /// The app bar of each window that keeps a strip. Only the main thread holds it.
    bars: Mutex<BTreeMap<InstanceId, Held>>,
}

#[cfg(not(windows))]
type Held = ();

#[cfg(not(windows))]
const fn keep<R: Runtime>(_: &WebviewWindow<R>, _: &InstanceId, _: Strip) -> tauri::Result<()> {
    Ok(())
}

/// No window keeps a strip off Windows.
#[cfg(not(windows))]
pub(crate) const fn hold<R: Runtime>(_: &WebviewWindow<R>, _: &InstanceId) {}

/// Notes that the window of `instance` is to keep `strip`, or on `None` none.
pub(crate) fn want<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId, strip: Option<Strip>) {
    let edges = app.state::<Edges>();
    let mut wanted = lock(&edges.wanted);
    match strip {
        Some(strip) => wanted.insert(instance.clone(), strip),
        None => wanted.remove(instance),
    };
}

/// Gives back the strip the window of `instance` keeps, as it has gone.
pub(crate) fn release<R: Runtime>(app: &AppHandle<R>, instance: &InstanceId) {
    want(app, instance, None);
    let bar = lock(&app.state::<Edges>().bars).remove(instance);
    drop(bar);
}

/// Gives back every strip, as the desk ends.
pub(crate) fn release_all<R: Runtime>(app: &AppHandle<R>) {
    let edges = app.state::<Edges>();
    lock(&edges.wanted).clear();
    let bars = core::mem::take(&mut *lock(&edges.bars));
    drop(bars);
}

/// Has `window`, of `instance`, keep the strip it is to keep and go there, or give its strip
/// back. It logs what fails, and then keeps none: the window shows or hides all the same.
pub(crate) fn apply<R: Runtime>(window: &WebviewWindow<R>, instance: &InstanceId) {
    let app = window.app_handle();
    let edges = app.state::<Edges>();
    let wanted = lock(&edges.wanted).get(instance).copied();
    let Some(strip) = wanted else {
        return release(app, instance);
    };
    if let Err(error) = keep(window, instance, strip) {
        tracing::warn!(%instance, %error, "cannot keep an edge of the screen");
        want(app, instance, None);
    }
}

/// The app bars themselves.
#[cfg(windows)]
mod shell {
    use qordia_core::{InstanceId, lock};
    use qordia_sys_windows::{AppBar, Rect};
    use qordia_types::reserved_edge_v1::Edge;
    use qordia_windows::{Area, Monitor, Strip, along};
    use tauri::{Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewWindow};

    use super::Edges;

    /// How many times a window that keeps a strip is put back there after it moves, for each
    /// strip, so it cannot fight another program for ever.
    const CORRECTIONS: u8 = 3;

    /// The app bar of a window, where the shell granted its strip, and how many times the window
    /// has been put back there.
    pub(super) struct Held {
        bar: AppBar,
        granted: Area,
        corrections: u8,
    }

    /// Registers `window` as an app bar, or again if the shell has forgotten it, has it keep
    /// `strip` on the primary monitor, and puts the window where the shell grants. A bar the
    /// shell does not answer about is given back.
    pub(super) fn keep<R: Runtime>(
        window: &WebviewWindow<R>,
        instance: &InstanceId,
        strip: Strip,
    ) -> tauri::Result<()> {
        let refused = |what: &str| -> tauri::Error {
            std::io::Error::other(format!("the shell {what}")).into()
        };
        let primary = window.primary_monitor()?;
        let primary = crate::host::monitor(&primary.ok_or_else(|| refused("lists no monitor"))?);
        let edges = window.state::<Edges>();
        let held = lock(&edges.bars).remove(instance);
        let bar = if let Some(Held { bar, .. }) = held {
            if bar.renew() {
                tracing::info!(%instance, "the shell had forgotten an edge, so it keeps it again");
            }
            bar
        } else {
            let window = window.hwnd()?.0.addr();
            AppBar::new(window).ok_or_else(|| refused("refused an app bar"))?
        };
        let granted = place(&bar, strip, &primary).ok_or_else(|| refused("did not answer"))?;
        let held = Held {
            bar,
            granted,
            corrections: 0,
        };
        lock(&edges.bars).insert(instance.clone(), held);
        put(window, granted)
    }

    /// Puts `window`, of `instance`, back in its strip if it keeps one and has left it. The system
    /// moves a window that lies in a strip it has just left out of the work area, after the shell
    /// has granted the strip.
    pub(crate) fn hold<R: Runtime>(window: &WebviewWindow<R>, instance: &InstanceId) {
        let edges = window.state::<Edges>();
        let mut bars = lock(&edges.bars);
        let Some(held) = bars.get_mut(instance) else {
            return;
        };
        let granted = held.granted;
        let position = window.outer_position().ok();
        let size = window.inner_size().ok();
        let there = position == Some(PhysicalPosition::new(granted.x, granted.y))
            && size == Some(PhysicalSize::new(granted.width, granted.height));
        if there || held.corrections >= CORRECTIONS {
            return;
        }
        held.corrections = held.corrections.saturating_add(1);
        drop(bars);
        tracing::info!(%instance, ?position, "a window left its strip, so it goes back");
        if let Err(error) = put(window, granted) {
            tracing::warn!(%instance, %error, "cannot put a window back in its strip");
        }
    }

    /// Puts `window` at `area`.
    fn put<R: Runtime>(window: &WebviewWindow<R>, area: Area) -> tauri::Result<()> {
        window.set_position(PhysicalPosition::new(area.x, area.y))?;
        window.set_size(PhysicalSize::new(area.width, area.height))
    }

    /// Asks the shell for `strip` all along its edge of `primary`, keeps its depth from where
    /// the shell puts it, and answers where the shell grants.
    fn place(bar: &AppBar, strip: Strip, primary: &Monitor) -> Option<Area> {
        let (edge, depth) = (sys_edge(strip.edge()), strip.depth(primary));
        let moved = bar.query(edge, rect(along(primary.area, strip.edge(), depth)))?;
        let kept = rect(along(area(moved), strip.edge(), depth));
        bar.set(edge, kept).map(area)
    }

    const fn sys_edge(edge: Edge) -> qordia_sys_windows::Edge {
        use qordia_sys_windows::Edge as Sys;
        match edge {
            Edge::Left => Sys::Left,
            Edge::Top => Sys::Top,
            Edge::Right => Sys::Right,
            Edge::Bottom => Sys::Bottom,
        }
    }

    fn rect(area: Area) -> Rect {
        let end = |start: i32, length: u32| start.saturating_add_unsigned(length);
        Rect {
            left: area.x,
            top: area.y,
            right: end(area.x, area.width),
            bottom: end(area.y, area.height),
        }
    }

    fn area(rect: Rect) -> Area {
        let length = |start: i32, end: i32| end.saturating_sub(start).max(0).unsigned_abs();
        Area {
            x: rect.left,
            y: rect.top,
            width: length(rect.left, rect.right),
            height: length(rect.top, rect.bottom),
        }
    }
}
